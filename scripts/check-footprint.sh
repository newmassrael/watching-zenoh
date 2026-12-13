#!/usr/bin/env bash
# SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
# SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
#
# check-footprint.sh — composable-framework footprint regression gate.
#
# R311bl mechanical gate. R311bj caveat (a)+(b) anchored the
# preset-cortex-m4-default footprint as a Round-N record but the
# values stay static unless a fresh Layer Q build measures them
# against a baseline. This script does the comparison so silent
# footprint creep (text drift / data drift) lands as a Layer Q
# FAIL instead of a successful Round N+k that quietly grew the
# composable-framework binary surface.
#
# North-star anchor: project_north_star Footprint test = "≥256
# bytes ROM reduction measurable when an atomic feature is
# disabled". The same 256-byte threshold is the per-axis tolerance
# band here, so a per-atomic-feature regression hits the gate at
# the same granularity the feature decomposition is decided.
#
# Axes:
#   text + data  — ROM axes. Hard gate, ±TOLERANCE bytes per axis.
#   bss          — RAM axis. Informational only. Per R311bj caveat
#                  (c) bss is dominated by HEAP_SIZE (256 KB
#                  embedded-alloc region) — a real preset deploy
#                  shrinks this and the baseline would drift on
#                  purpose. RAM regression detection belongs to a
#                  separate gate driven by lwIP MEM_SIZE +
#                  BoxFuture-per-spawn budget, not to this script.
#
# Usage:
#   scripts/check-footprint.sh <target-triple> [artifact]
#
# artifact (default `qemu-demo`):
#   qemu-demo      — deploy/mcu-qemu-demo (the bare lwIP UDP floor; §6.7)
#   multicast-e2e  — deploy/mcu-multicast-e2e (the full multicast profile;
#                    R311mi). mps2-class targets only.
#
# Exit codes:
#   0  PASS (within band, or SKIP)
#   1  FAIL (out of band)
#   2  setup error (unknown target / bad argument)
set -uo pipefail

# The binaries measured are products of this checkout, so they are read where the artifact root
# puts them (scripts/lib/artifact-root.sh): the checkout unless WZ_ARTIFACT_ROOT is set.
# shellcheck source=scripts/lib/artifact-root.sh
source "$(dirname "${BASH_SOURCE[0]}")/lib/artifact-root.sh"
wz_artifact_root_init || exit 2

# ─── baseline ───────────────────────────────────────────────────────
#
# Per-target-triple baseline. Authoritative source: R311bj caveat
# (a)+(b) on §feature-inventory--composable-framework-atomic--
# preset-catalog/6-presets/6-7-preset-cortex-m4-default. Update
# both this table AND the §6.7 caveat together via a new Round
# entry — never one without the other (atomic ledger + CI gate
# must record the same footprint truth).
# shellcheck disable=SC2034  # resolved through the `declare -n _bt/_bd/_bb`
                            # namerefs in the `case "$artifact"` dispatch below; shellcheck
                            # cannot follow a nameref, so the use is invisible to it.
declare -A BASELINE_TEXT=(
    # R311bq — thumbv6m baseline drops from 23660 -> 18584 (-5076 B)
    # because the microbit deploy now goes through the sync-only main
    # branch (cfg(not(target_has_atomic = "32")) in main.rs). The async
    # path's CoopRuntime + spawn wrapper + executor + timer queue
    # symbols are no longer referenced from .text, so LTO + dead-code
    # elimination drops them. The new figure is the honest "lwIP +
    # cortex-m-rt + portable-atomic + LwipUdpSocket<128, 2> sync
    # send/recv" baseline for nrf51-class deploys.
    #
    # R311iu — all four targets rebased upward for the R311ir lwIP IGMP
    # feature (scout multicast RX, udp/224.0.0.224:7446). LWIP_IGMP=1
    # links igmp.c into every runtime-coop build via netif_set_up ->
    # igmp_start, independent of whether the Rust side ever joins a
    # group, so the cost is unconditional on this demo. Symbol-level
    # attribution on the thumbv7m ELF: 761 B of igmp_* .text (igmp_send
    # 164 / igmp_input 152 / igmp_lookup_group 76 / igmp_tmr 72 /
    # igmp_start 52 / igmp_init 28 / ...), the balance being the ip4
    # multicast-input path + the lwIP cyclic timer table entry + the
    # netif IGMP wrappers. thumbv6m grows more (+1024 vs +896) because
    # ARMv6-M lacks Thumb-2 so the same IGMP C compiles to more
    # instructions. Was: 18584 / 23652 / 23724 / 24548.
    #
    # R311y17 — rebased after the R311y15 monotonic-clock fix in
    # deploy/mcu-qemu-demo/src/main.rs. SystickClock gained a `last_us`
    # AtomicU64 monotonic floor (now_us() clamps its raw wraps-based
    # reading up to the max previously returned) to honour the
    # ClockSource monotonic contract; that 64-bit CAS clamp is emitted at
    # both now_us call sites (sys_now + SystickClockRef), growing demo
    # .text by ~216 B on CI's arm-none-eabi-gcc (+304 on thumbv7m put it
    # out of the +-256 band). text-only growth (data flat; bss INFO).
    # Was: 19608 / 24548 / 24636 / 25460 (R311iu).
    #
    # R311y21 — rebased after the SystickClock SSOT extraction into
    # wz-mcu-clock. The reload counter widened AtomicU32 -> AtomicU64 (the
    # 49.7-day overflow-freeze fix): on ARMv7-M (M3/M4/M7/M33) the 64-bit
    # atomic has no native instruction, so the ISR fetch_add + the two
    # now_us snapshot loads route through critical-section, growing mps2
    # .text by ~456..500 B (local arm-none-eabi-gcc). thumbv6m barely moves
    # (+8) because ARMv6-M already pays critical-section for every atomic
    # width, so the u32->u64 widening is free there. text-only growth
    # (data flat; bss INFO, +4 on thumbv6m for the wider static).
    # Local-gcc figures; a CI-gcc follow-up rebase may shift them <=256 B
    # per the footprint-baseline-CI-gcc rule. Was: 19764 / 24852 / 24920 /
    # 25744 (R311y17).
    #
    # R311y267 — REBASED ONTO A REPRODUCIBLE MEASUREMENT, and the "CI-gcc
    # follow-up rebase" rule the R311y21 note above cites is RETIRED as false.
    # arm-gcc was never the variable: the CI runner and this dev host carry the
    # byte-identical gcc 10.3.1 / binutils 2.38 / newlib 3.3.0 packages. The
    # two real variables were (1) an UNPINNED rustc in hosted CI, which floated
    # 1.96 -> 1.97 on 2026-07-09 and moved codegen, and (2) ABSOLUTE BUILD PATHS
    # embedded in .rodata (which berkeley `size` counts as `text`), so the
    # number partly measured the build directory's path length. Both are now
    # removed by construction: rust-toolchain.toml pins the compiler, and Layer Q
    # builds with --remap-path-prefix (re-asserted per measurement by the
    # path-normalisation gate below, which FAILs rather than silently measuring
    # a path-polluted binary). All four figures are confirmed byte-identical on
    # the hosted runner (R311y268 read them back from the first green Layer Q).
    # Was: 19772 / 25352 / 25420 / 26200 (R311y21, path-polluted local-only
    # figures).
    #
    # R2776 — +368 / +476 / +468 / +476 for the stack budget check (open-debt
    # item 805): the demo now paints its stack region at entry and, before
    # PASS, reads the peak back through `wz_mcu_stack` and prints it. That is
    # the whole delta, measured as a DIFFERENCE on one host with one toolchain:
    # Layer Q at e03eb9e7 read 19772 / 25292 / 25324 / 26132 and with this
    # change 20140 / 25768 / 25792 / 26608, and each difference is added to the
    # hosted baseline above rather than the local absolute copied in. ⚠ The
    # host this was measured on carries arm-none-eabi-gcc 13.2.1 where the
    # hosted runner carries 10.3.1, so R311y267's "byte-identical gcc" no longer
    # holds for it: the local absolutes sit a few bytes off the hosted ones
    # (-8 / -4 / -36 / -16 at e03eb9e7), which is exactly why only the delta
    # transfers. bss did not move (+0 on every target). Was: 19780 / 25296 /
    # 25360 / 26148 (R311y267).
    # R2808 — explicit critical-section clock cells remove the interrupt
    # deadlock (item 815). Same-toolchain before/after text deltas are
    # -84 / -896 / -904 / -816 B. Apply those deltas to the hosted baseline;
    # the local gcc 13.2.1 absolute remains 8 / 4 / 36 / 16 B below it.
    # On M3/M4/M33 the now-unused atomic fallback support removes 2156 B
    # of bss. The +/-256 B ROM tolerance is unchanged.
    # 2026-11-28 -- the image makes its runtime in the form an MCU image ships: its task table and
    # timer table reserved at the making for its one task and its one sleep
    # (`CoopRuntime::try_reserved_for_one`, one cell of the echo task's `cell_bytes_of` and one
    # timer entry), where it made the tables that grow (`CoopRuntime::try_new`). The three targets
    # that take the async path measure that form from here, which links no growth of either table
    # and no walk of many cells; thumbv6m takes the sync path and does not move. The figures below
    # were read of the growing form (11-23; thumbv7m read 26520 at cd4e64b41a, after the task-table
    # executor); the reserved form is expected 1.2 to 1.9 KB under that reading
    # (docs/c-abi-migration/mcu-executor-diet.md, step 3), and its own reading is what holds them.
    # 2026-12-01 -- read of the reserved form (Layer Q, branch mcu-1201 at 15e18a507a, against main
    # at efd365871c the same hour on the same host): the reserved runtime of 1c642fd4d9 (the image's
    # one task in one cell of its `cell_bytes_of`, one timer entry) measures 23872 / 23924 / 24864 on
    # thumbv7m / thumbv7em-hf / thumbv8m.main, 2772 / 2772 / 2740 B under main's reading of the
    # growing form (which stood +1768 / +1772 / +1796 over the rows here), so the rows move down to
    # it; thumbv6m takes the sync path and read 19928 (-136, inside the band), held as read. data 4
    # on each; the mps2 bss reads 270120 (INFO). Was: 20064 / 24876 / 24924 / 25808.
    # 2026-12-03 -- the image links with rust-lld's identical code folding (its build.rs,
    # docs/design/icf-link-folding.md section 10): read by the main session at 027519cb22 with and
    # without it, -24 / -24 / -28 on thumbv6m / thumbv7m / thumbv7em-hf. Layer Q of the folding
    # tree merged onto main (rustc 1.97.0, gcc 13.2.1) reads those three +0 against these rows and
    # thumbv8m.main 24840, -24, which is held as read. Was: 19928 / 23872 / 23924 / 24864.
    ["thumbv6m-none-eabi"]=19904
    ["thumbv7m-none-eabi"]=23848
    ["thumbv7em-none-eabihf"]=23896
    ["thumbv8m.main-none-eabi"]=24840
)
# shellcheck disable=SC2034  # resolved through the `declare -n _bt/_bd/_bb`
                            # namerefs in the `case "$artifact"` dispatch below; shellcheck
                            # cannot follow a nameref, so the use is invisible to it.
declare -A BASELINE_DATA=(
    ["thumbv6m-none-eabi"]=4
    ["thumbv7m-none-eabi"]=4
    ["thumbv7em-none-eabihf"]=4
    ["thumbv8m.main-none-eabi"]=4
)
# shellcheck disable=SC2034  # resolved through the `declare -n _bt/_bd/_bb`
                            # namerefs in the `case "$artifact"` dispatch below; shellcheck
                            # cannot follow a nameref, so the use is invisible to it.
declare -A BASELINE_BSS=(
    # R311iu — +184 B uniform across all targets: the IGMP memp pool
    # (memp_memory_IGMP_GROUP_base 131 B + memp_tab_IGMP_GROUP 4 B +
    # ip4_default_multicast_netif 4 B + netif IGMP state). Target-
    # independent static pool, which is why the delta is identical on
    # the slim M0+ <128, 2> socket and the mps2 <1500, 8> default. bss
    # is INFO-only (HEAP_SIZE-dominated, R311bj caveat (c)); rebased for
    # an honest INFO delta. Was: 11868 / 269916 / 269916 / 269916.
    # R311y20 — rebased to the measured value (INFO axis, but the script's own
    # table+caveat co-maintenance rule means a recorded number must not be left
    # knowingly stale). +8 B from the R311y15 SystickClock `last_us` AtomicU64
    # static; the larger mps2 delta (270100 -> 272268) is accumulated lwIP/pool
    # drift since R311iu. Was: 12052 / 270100 / 270100 / 270100.
    # R311y21 — thumbv6m +4 (12060 -> 12064): the reload counter widened to
    # AtomicU64 in the wz-mcu-clock SSOT (4 extra static bytes). mps2 flat.
    # 2026-12-01 -- mps2 +8 (270112 -> 270120), read with the reserved runtime's text rows above.
    ["thumbv6m-none-eabi"]=12064
    ["thumbv7m-none-eabi"]=270120
    ["thumbv7em-none-eabihf"]=270120
    ["thumbv8m.main-none-eabi"]=270120
)

# ─── multicast-e2e baseline ─────────────────────────────────────────
#
# The `multicast-e2e` artifact (deploy/mcu-multicast-e2e) links the FULL MCU
# multicast feature profile (session-lwip + transport-multicast +
# transport-fragmentation + codec-push) via run_multicast_e2e. Authoritative
# source: the §6.9 preset-mcu-multicast-pub footprint caveats (R311mj gave the
# profile a living preset Section, mirroring §6.7's anchor for the
# cortex-m4-default artifact; the figures originate from R311mi). Update this
# table AND the §6.9 footprint caveats together via a new Round entry — never
# one without the other (atomic ledger + CI gate record the same footprint
# truth), exactly as §6.7 governs the qemu-demo table.
#
# mps2-class only (M3 / M4 / M7): the 32 x 1536 multicast rx pool (~49 KB,
# slim-toggle-independent) does not fit nrf51's 16 KB SRAM, so there is no
# thumbv6m baseline (a slim multicast pool is a deferred item). .text is the
# multicast transport's ROM over the bare-UDP floor (~50 KB vs mcu-qemu-demo's
# ~20 KB); data the static .data; bss the 256 KB heap + lwIP/IGMP pools
# (HEAP_SIZE-dominated, INFO-only per the R311bj caveat (c)).
# shellcheck disable=SC2034  # resolved through the `declare -n _bt/_bd/_bb`
                            # namerefs in the `case "$artifact"` dispatch below; shellcheck
                            # cannot follow a nameref, so the use is invisible to it.
declare -A BASELINE_MC_TEXT=(
    # R311mi — initial measurement (cross-test lwIP port, opt-level=s + LTO).
    # R311pr — rebased after multicast/session feature accretion since R311mi
    # (R311mp~ns: publish/subscribe SSOT, Session typestate, seam refactors,
    # declare routing). text-only growth (data/bss flat), verified feature-driven
    # by symbol breakdown + 23-commit closure log; not a leak. Old: 50680/50484.
    # R311wz — SHRANK after the SCE pin bump to ba65f7a1b: the VLE 9-byte-cap fix
    # moved each codec's inline LEB128 emit to one shared runtime write_vle_uN
    # call, so the codec-heavy multicast binary lost duplicated VLE loops.
    # text-only reduction (data/bss flat); a code-size improvement, not a leak.
    # Old: 51260/51320 (R311pr).
    # R311y21 — GREW after the SystickClock SSOT extraction into wz-mcu-clock:
    # this bin GAINED the monotonic floor (it carried the pre-R311y15 floorless
    # copy) AND the AtomicU32 -> AtomicU64 reload-counter widening, both routed
    # through critical-section on ARMv7-M; +444 (M3) / +560 (M4F) local
    # arm-none-eabi-gcc. text-only growth (data flat); a CI-gcc follow-up rebase
    # may shift these <=256 B. Old: 50292/50328 (R311wz).
    # R311y215 — GREW after the transport-qos per-priority QoS transport: the
    # reassembly ChainKey / Fragment descriptor, InboundFrame::{Frame,Fragment},
    # and DriverLoopOutcome::{Fragment,RxSnRejected} carry a `priority`
    # UNCONDITIONALLY (DEFAULT-keyed on this non-qos multicast build — transport-qos
    # is alloc-only, never enabled on MCU), plus the ext_qos ext-chain projection
    # (ext_qos_priority) compiles into the inbound decode. text-only growth
    # (data/bss flat), +200 (M3) / +260 (M4F): the uniform priority data-path is
    # kept cfg-free by design (no per-feature cfg-skew; the MCU pays the named
    # faithfulness-over-cost debt paid down later via the systematic Ownership seam,
    # not per-feature gating). Old: 50736/50888 (R311y21).
    # R311y267 — REBASED ONTO A REPRODUCIBLE MEASUREMENT. This artifact is where
    # the defect surfaced: hosted CI's Layer Q was red for ~20 pushes (from
    # e81d7a50, 2026-07-09) on a multicast .text the local pre-push run-ci read
    # as in-band. The code never regressed. Two environment variables were being
    # measured as if they were code — an unpinned rustc in CI (1.96 -> 1.97 on
    # the very day the streak began) and the absolute build path embedded in
    # .rodata. The same commit + same rustc measured 50964 built under a
    # 2-character path (`/w`), 51164 under a 25-character developer checkout and
    # 51344 under the runner's 47-character
    # /home/runner/work/watching-zenoh/watching-zenoh — a 380 B spread on
    # identical code against this +-256 B band, ordered purely by path length.
    # The middle path is given as its LENGTH and not its spelling: the number is
    # what the measurement rests on, and a developer's home layout is not a fact
    # this repository publishes (the External-references rule in CLAUDE.md, and
    # the reason `scripts/lib/home-path-scan.sh` exists).
    # rust-toolchain.toml + Layer Q's --remap-path-prefix remove both. thumbv7m
    # is byte-identical everywhere (50956 on this host, in a runner-path
    # container, and on the runner itself).
    #
    # thumbv7em-hf carries a KNOWN +4 B RESIDUAL: the runner reads 51100 against
    # this host's 51096. R311y268 root-caused it by ELF diff — .rodata is
    # IDENTICAL (the path-length term really is gone; that was the 380 B one) and
    # the 4 B is .text alignment jitter, because cargo derives a crate metadata
    # hash from the package PATH, which perturbs symbol hashes and thus padding.
    # It is not proportional to path length (5 of the 6 gated axes are +0) and is
    # 1.5% of the band, so it is carried, not chased. Do NOT read "reproducible"
    # as "bit-identical": the unbounded term is eliminated, a few bytes of layout
    # jitter are not. Old: 50936/51148 (R311y215, path-polluted local figures).
    # R311y519 — GREW after the R311y510 SCE pin bump to 43695e572, and the
    # bytes are NAMED rather than absorbed. `18d2d870^` measures 50956 (+0, the
    # figure below) and `18d2d870` measures 51368; the entire +412 is that one
    # commit, with nothing since contributing. Per-symbol ELF diff of the two
    # builds:
    #   +1020 / -974  MsgPut::try_into_owned -> try_into_owned_in::<Heap>
    #    +470         wz_session_core::network_message::parse_frame_payload
    #    -176         the heapless IntoIter collect-shunt it absorbed by inlining
    #    +286 / -286  WireexprVariant (byte-neutral rename)
    #    +164 / -142  ExtEntryVariant
    # So the storage-profile RENAME is near byte-neutral; the real term is the
    # decode path re-inlining around the new generic seam. Total `t` symbols
    # 46150 -> 46552 (+402) against a +412 section delta.
    #
    # NOT a leak, and the semantic half was checked rather than assumed: the
    # emit resolves `SceString<128>`/`SceBytes<256>` to `HeapStr`/`HeapBytes`
    # because the generated `try_into_owned` picks "growable where an allocator
    # exists, inline on the heap-free tier", and THIS artifact deliberately
    # carries a `#[global_allocator]` (embedded-alloc, `deploy/mcu-multicast-e2e`
    # manifest + `main.rs`). bss is unchanged at 272268 on both axes. The
    # heap-free MCU artifacts do not take this term.
    #
    # Both axes are byte-identical to the runner again (thumbv7m 51368, hf
    # 51288 measured here and on the hosted job), so R311y267's reproducibility
    # property survives the bump. Old: 50956/51096 (R311y267).
    #
    # R311y582 — rebased for the A1 ext-chain work, and the total is ATTRIBUTED
    # rather than absorbed, because only part of it belongs to this round. Three
    # measurements on this host, same toolchain (rustc 1.97.0 / gcc 10.3.1),
    # `bash scripts/run-ci.sh --layer Q` each time:
    #
    #   | tree                              | thumbv7m | hf    |
    #   |-----------------------------------|----------|-------|
    #   | at this baseline, no A1 changes   | 51584    | 51428 |
    #   | + the chain-saturation check      | 51888    | 51660 |
    #   | + max-depth 4 -> 8 (this rebase)  | 52064    | 51840 |
    #
    # So of the +696 / +552 against the old figure: +216 / +140 was ALREADY
    # THERE and belongs to some round between R311y357 and R311y581 — the
    # +-256 band absorbed it silently, and the next change to touch this
    # artifact was always going to pay the accumulated total. That is a
    # property of a tolerance band worth stating: it hides drift up to the
    # band width, and hands the bill to whoever arrives next.
    #
    # This round's own share is +480 / +412, in two parts. +304 / +232 is the
    # chain-saturation check at the network dispatch seam, which stops a wz
    # node acting on a message whose extension chain never terminated (a
    # SILENT misread today, not an error — see
    # `wz-session-core::ext_chain::chain_saturated`). That is correctness and
    # is not negotiable against ROM. The remaining +176 / +180 is `max-depth`
    # 4 -> 8 across the fifteen entry-flag chains in `sources/codecs/*.scxml`,
    # which buys tolerance: wz can now READ a message carrying five to eight
    # extensions rather than only refuse it safely. It also removes an
    # unexplained asymmetry — the transport chain has read 8
    # (`parse_error::MAX_EXT_CHAIN_DEPTH`) since R68c while the network and
    # payload chains read 4.
    # R311y592 — REBASED, and the bytes are ATTRIBUTED TO ONE COMMIT rather than
    # to "the arc". Hosted CI went red on `de5b8175` at hf=52124 (+284); the same
    # Layer Q on this host reads 52124 too, byte-identical, so R311y267's
    # reproducibility property held and the growth is CODE, not environment.
    #
    # Bisected by building `--layer Q` at each commit of the y589..y591 arc:
    #
    #   | commit                                    | hf    | delta |
    #   |-------------------------------------------|-------|-------|
    #   | 24c2f624 (at the y582 baseline)           | 51840 |    +0 |
    #   | 6bc3d3df the ext-chain cliff removal      | 51700 |  -140 |
    #   | b0b94672 the ChainStaging seam            | 52124 |  +424 |
    #   | cb4890e5 io_uring / 07a721b2..de5b8175    | 52124 |    +0 |
    #
    # So the cliff removal SHRANK this artifact and the whole overshoot is one
    # commit: `b0b94672`, which made `ReassemblyDispatcher` generic over a
    # `ChainStaging` arena so `preset-ap-full` can reserve its reassembly memory
    # up front. Per-symbol ELF diff of `6bc3d3df` vs `b0b94672` (arm-none-eabi-nm
    # -S, `t`/`T` only) names +266 of the +424:
    #
    #   +178  __cortex_m_rt_main            (the inlined dispatcher body)
    #   +108 / -64  Slot::release           (now takes `&mut S` to hand the
    #                                        chain's staging back to the arena)
    #    +90 / -90  HeapStaging::append vs the old private `stage::<1000>` (net 0)
    #    +38  core::option::expect_failed   (NEW — see the debt note below)
    #     +6  ReassemblyDispatcher::abort_channel
    #
    # The remainder is padding / .rodata layout.
    #
    # INTENTIONAL, and stated precisely: this artifact never instantiates the
    # reserved arena. It runs the default `HeapStaging`, whose module doc calls
    # itself "byte-for-byte the pre-seam behaviour" — true of SEMANTICS (the
    # bytes still land in one growable buffer per chain, the explicit CAP
    # comparison is preserved, and Q.6 boots and passes on all three mps2 boards)
    # and false of ROM by 424 bytes on hf / 8 on thumbv7m. A generic seam is not
    # free at the instantiation site even when the instantiation is the old
    # behaviour. That is the cost of putting the deploy decision behind a trait,
    # and it is accepted here rather than absorbed silently.
    #
    # NAMED DEBT, not paid in this round: 38 of those bytes are
    # `core::option::expect_failed`, i.e. a PANIC-FORMATTING path this MCU binary
    # did not carry before. It arrives because `Slot` now stores `key: Option<_>`
    # and `chain: Option<S::Chain>` — ONE fact in two Options, whose agreement the
    # four new `.expect("a completed chain has staging")` sites assert at runtime.
    # Folding them into a single `Option<Armed<S>>` would delete both the
    # duplicated invariant and the panic path. Left undone deliberately: it is a
    # dispatcher-wide refactor and it does not on its own bring hf back inside the
    # +-256 band (424 - 38 = 386).
    #
    # thumbv7m: 52072 here / 52068 hosted. The 4 B spread is the R311y268
    # crate-metadata alignment jitter, carried as documented. The hosted figure is
    # recorded below because the hosted job is the gate that blocks main.
    # Old: 52064/51840 (R311y582).
    #
    # R311y607 — REBASED for the multicast JOIN decode, and the bytes are
    # attributed to ONE commit by measurement rather than to "the y605 arc".
    #
    # This gate was RED ON HOSTED CI FOR TWO ROUNDS before anyone read it.
    # R311y605 pushed the growth and did not read its run; R311y606 DID read
    # that run (31269002927), root-caused Layer C0's `import tomllib`, and
    # stopped there — but C0 and Layer G+Q are SEPARATE JOBS, so G+Q was not
    # among the 29 steps C0 hid. It was independently red and went unnamed.
    # A red run's failures are counted PER JOB, not per hidden step.
    #
    # Bisected by building `deploy/mcu-multicast-e2e` at each commit of the
    # y605 arc on one host, one toolchain, with the R311y267 path remap:
    #
    #   | commit                                   | thumbv7m | delta |
    #   |------------------------------------------|----------|-------|
    #   | 1f7d2f2f (at this baseline, y604 tip)    | 52064    |    +0 |
    #   | 2d9d6918 the multicast JOIN decode       | 52584    |  +520 |
    #   | 2c066f95 / 9417acc1 / 183a2e96 (y605)    | 52584    |    +0 |
    #   | 30911aa2 .. 7f7de6c9 (the whole of y606) | 52580    |    -4 |
    #
    # So the entire overshoot is `2d9d6918`, and y606 — the SCE pin bump, the
    # rx_ring ARM half, IP fragment reassembly — contributed NOTHING to it.
    # Per-symbol ELF diff of `1f7d2f2f` vs `2d9d6918` (arm-none-eabi-nm -S):
    #
    #   +466  wz_session_core::join_decode::decode_join_body   (NEW)
    #   +424  wz_session_core::inbound::parse_inbound          (the JOIN arm)
    #   -442  __cortex_m_rt_main                               (re-inlining)
    #   +258/-258  .Lanon .rodata (byte-neutral, hash renamed)
    #
    # INTENTIONAL: this artifact is the MULTICAST profile, and JOIN is the
    # announcement message of zenoh's multicast session group. Before
    # `2d9d6918` it parsed successfully as `Unknown { mid: 7 }` — the ROM was
    # smaller because the binary could not read the one message its own
    # transport mode exists to carry. Paying 520 B to stop misreading it is
    # the trade this artifact exists to make.
    #
    # Hosted figures recorded (the hosted job is the gate that blocks main):
    # 52588 on both axes. This host reads 52580 / 52552 — a -8 / -36 spread
    # that is NOT the R311y268 metadata jitter but arm-none-eabi-gcc 13.2.1
    # here against the pinned 10.3.1 there, which changes the newlib/libgcc
    # objects the link pulls in. Both sit inside the +-256 band against the
    # hosted figure, so one baseline still governs both machines; a local
    # reading is a direction, not an authority. Old: 52068/52124 (R311y592).
    #
    # R311y636 — GREW after R311y633 made the multicast receiver walk its
    # datagram to the end instead of reading only its front. Attributed to ONE
    # commit rather than to an arc: Layer G+Q was green at `1487b071` (y632)
    # and red at `7702864a` (y635), and `7bc26dd6` is the only production-code
    # commit between them — y634 and y635 add tests to wz-integration-tests,
    # which this artifact does not link. Built here at both ends, one host, one
    # toolchain, with the R311y267 path remap:
    #
    #   | commit                                  | thumbv7m | delta |
    #   |-----------------------------------------|----------|-------|
    #   | 1487b071 (y632 tip, at this baseline)   | 52820*   |    +0 |
    #   | 7702864a (y635 tip, the red run)        | 53372*   |  +552 |
    #
    #   (*) un-remapped readings, kept only because both ends were measured the
    #   same way; the remapped lane reads 53096 / 53092 at the second row.
    #
    # Per-symbol ELF diff of those two (arm-none-eabi-nm -S, demangled sums):
    #
    #   +1314  wz_session_core::inbound::parse_inbound_consuming  (NEW here)
    #   -1214  wz_session_core::inbound::parse_inbound            (superseded)
    #    +366  __cortex_m_rt_main                                 (the walk)
    #     +16  .Lanon .rodata                                     (hash rename)
    #
    # INTENTIONAL, and the same trade the R311y605 row above records. A walk
    # needs to know where each message ENDS, so the binary swaps a decoder that
    # cannot say (`parse_inbound`) for one that can (`parse_inbound_consuming`)
    # — that swap, not the loop, is 1300 of the 552 net bytes. Before it, a
    # group member's data frame batched behind its JOIN or its keepalive was
    # dropped by this profile, and zenoh batches by DEFAULT
    # (`zenoh-transport-1.5.0/src/common/pipeline.rs:318`). The ROM was smaller
    # because the binary read one message per datagram and the wire carries
    # more.
    #
    # Hosted figures recorded: 53100 / 53128 — the two axes DIVERGE for the
    # first time on this artifact (28 B), so they are no longer one number.
    # This host reads 53096 / 53092 under the remap: -4 / -36, the same shape
    # the row above records. Old: 52588/52588 (R311y605).
    # R311y878 — GREW when `parse_inbound` learned transport OAM (MID 0x00),
    # and the bytes are NAMED rather than absorbed. Same host, same run, one
    # thing changed: the arm was made unreachable (`T_MID_OAM if false`) and
    # re-measured at 53284 / 53344, so the arm's own body is +480 (M3) / +452
    # (M4F). The rest — ~184 / ~216 against the hosted figures above — is the
    # `InboundFrame::Oam` variant and its plumbing (`kind_name`,
    # `ext_admission`, the `ReservedEncoding` error and its `Display`, the
    # drop-census bucket) plus this host's path jitter, which the row above
    # records as a -4 / -36 spread on identical code.
    #
    # WHY AN MCU PARTICIPANT PAYS IT, since this profile is not an analyzer:
    # `Unknown { mid }` reports a consumed length of ZERO, and the multicast rx
    # path walks a BATCH (`multicast_rx.rs` -> `parse_inbound_consuming`). An
    # OAM it cannot measure therefore stops the walk and drops every message
    # BEHIND it in the same datagram — not just the OAM. The 480 bytes buy the
    # ability to step over one, which is a property of the participant and not
    # of the reader. Measured on the build machine under the Layer Q remap.
    #
    # The figures below are the DELEGATED shape (`decode_oam` and
    # `decode_keep_alive` behind `#[inline(never)]`), which Layer F's codec
    # elision lane required; against the inline shape those attribution
    # readings came from, thumbv7m is -68 and thumbv7em-hf is +0.
    # Old: 53100/53128 (R311y636).
    #
    # Round 1953 — GREW across two SCE pin bumps, and the bytes are attributed
    # UPSTREAM by measurement rather than inferred here. This is the first
    # baseline move on this artifact whose cause is a LINKED submodule runtime
    # rather than anything in this tree: `mcu-multicast-e2e` links
    # `sce-rust-runtime` from inside `vendor/sce`, so a pin bump moves the
    # binary even when the generated `out/**` is byte-identical.
    #
    # WHAT THE BYTES ARE. Two upstream commits, one axis: `37a47335a3` and
    # `e00d4eee04` add a per-macrostep microstep CEILING and the report a host
    # reads when a document exhausts it. Upstream bisected each range to
    # exactly one commit and then weighed them on a probe that instantiates
    # `Engine<P>` for an MCU target, four pins built at one fixed path:
    #   1072 -> 1418 (+346) -> 1418 (+0) -> 1666 (+248) = +594 per
    # instantiation on `thumbv7em-none-eabihf` at `opt-level = "z"`. The `+0`
    # middle row is the control: the instrument tracks the engine, not the
    # toolchain.
    #
    # WHY IT IS NOT GATEABLE, which is why this is a baseline move and not a
    # fix. Of the 594, **550 (93%) is the bound itself** — the budget
    # arithmetic and the guard that stops a refused chain being handed a second
    # budget. A capability flag that switched it off would let a policy opt out
    # of TERMINATING, and SCXML 3.13 permits a macrostep that never ends, so
    # the engine refuses to walk one rather than asking. Only 44 B (7%) is the
    # report, which upstream has since put behind `no_macrostep_diagnostics`;
    # that is worth 44 x 3 = 132 B here (this image instantiates THREE engines)
    # and was not reachable when this baseline moved. Taking it later lands
    # -132, inside the +-256 band, so it does not re-red this gate.
    #
    # WHAT WAS RULED OUT BY MEASUREMENT, not by argument: the logging. This
    # image installs no `log` logger, so at `lto = true` LTO already discards
    # the whole `sce_log_error!` path; `release_max_level_off` buys +0 here
    # (proved against an `lto = false` control where the same feature is worth
    # -6468 B). The scheduler was ruled out too — `NEEDS_EVENT_SCHEDULER` is
    # `false` on all eight generated policies and its guard folds at
    # `engine.rs:955`, inside `step_in_turn`, which is not the function that
    # grew.
    #
    # WARNING FOR THE NEXT ATTRIBUTION ON THIS ARTIFACT: do NOT read a
    # per-symbol delta on `run_main_event_loop` as its cost. It ABSORBS its
    # callees — upstream's table has it growing 528 B in a range where the
    # whole engine grew 346, because `check_eventless_transitions` and
    # `process_internal_queue` were inlined into it while other symbols shrank.
    # `check_eventless_transitions` also has two callers (`engine.rs:2030` and
    # `:2418`), so a sum over the loop symbol alone undercounts in the other
    # direction. This gate is unaffected: it weighs whole-section `text`, not
    # symbols. `scripts/lib/footprint_attribution.py --old A --new B --nm
    # arm-none-eabi-nm --scope 'Engine<'` prints sizes, instance counts and the
    # scope total, and tags a growth that vanished callees explain as absorbed.
    #
    # Round 1955 — SHRANK, and this is the 7% of the paragraph above being
    # claimed. `wz-session-core`'s new `no_macrostep_diagnostics` profile
    # selector forwards to the upstream flag, and this image's composition
    # boundary sets it: -144 B (M3) / -152 B (M4F), measured on this host with
    # the pin at `0ac56f1a`. Setting it asserts that nothing on this image
    # reads the truncated-macrostep counters, which is checked rather than
    # assumed — no crate in this tree names them, and upstream `#[cfg]`s the
    # accessors away so a false assertion would not compile.
    #
    # The BOUND is untouched and is the other 93%; see the paragraph above for
    # why it should stay that way.
    #
    # These are the hosted figures MINUS the locally-measured deltas, because
    # the delta is what transfers across toolchains and the absolute is not
    # (this host reads 4 B under CI on M3, 36 B on M4F). Old: 55308/55420
    # (Round 1953, hosted run 32437029707, +1612 / +1624 over R311y878).
    #
    # Round 2047 — GREW across ONE SCE pin bump, and this is the THIRD instance
    # of the mechanism Round 1953 named: `mcu-multicast-e2e` links
    # `sce-rust-runtime` out of `vendor/sce`, so a pin moves this binary even
    # when the generated `out/**` does not. R2045 bumped `6399fad49c` ->
    # `87f4b1d831` and checked EXHAUSTIVELY that every changed line of `out/**`
    # was a `template-hash` comment. That was true, and it is the other half of
    # the same fact rather than a contradiction of this one: the emit did not
    # move, the LINKED RUNTIME did.
    #
    # THE WHOLE DELTA IS THE PIN, established by building the same tree at both
    # pins in ONE working directory so the path-derived and toolchain terms
    # cancel (R311y267's property, used as an instrument here):
    #
    #   | vendor/sce                | M3 text | M4F text |
    #   |---------------------------|---------|----------|
    #   | 6399fad49c (the old pin)  |   55160 |    55232 |
    #   | 87f4b1d831 (the new pin)  |   55624 |    55564 |
    #
    # The old-pin build sits 4 B under / 36 B under the baseline below it, i.e.
    # IN BAND — so nothing between Round 1955 and R2045 contributed, and the
    # +464 / +332 belongs entirely to the bump.
    #
    # WHICH UPSTREAM COMMITS, bisected on M3 (the byte-stable axis) across the
    # four commits of the range that touch `backends/rust/runtime/`:
    #
    #   | upstream commit                              | M3 text | delta |
    #   |----------------------------------------------|---------|-------|
    #   | f3765c95c9 enter a saved configuration       |   55160 |    +0 |
    #   | 27670e5441 configuration links by label      |   55160 |    +0 |
    #   | b261c8a076 W3C B.2.8.1 payload reading       |   55264 |  +104 |
    #   | 314959ac27 event reached a stopped machine   |   55624 |  +360 |
    #
    # Two `+0` rows, which are the control: the instrument tracks the engine
    # rather than the toolchain, the same role upstream's middle row played in
    # Round 1953's table.
    #
    # WHERE THE BYTES LANDED, by per-symbol ELF diff of the two pin builds
    # (`arm-none-eabi-nm -S`, `t`/`T` only; total 49792 -> 50252 = +460, which
    # is the whole section delta):
    #
    #   +328  sce_rust_runtime::engine::Engine<..>, across THREE instantiations
    #         MulticastPeerPolicy       +22 process_event / +70 run_main_event_loop
    #         ReassemblySlotPolicy      +58 process_event (NEW symbol) / +84
    #         SessionFsmMulticastPolicy +22 process_event / +72 run_main_event_loop
    #   +174  __cortex_m_rt_main -- the ABSORBER; see the warning above, its
    #         delta is not its own cost and the NEW +58 symbol is part of why
    #    -42  wz_session_core::reassembly_dispatch, which shrank
    #     +0  sce_forge_runtime -- `CodecError as Debug::fmt` is a pure rename
    #         (`.168` -> `.170`), 44 B on both sides
    #
    # NOT GATEABLE FROM HERE, and the shape is worth stating because it is the
    # same one Round 1955 claimed 132 B from. `314959ac27` adds a REPORT, not a
    # refusal: `unseen_external_events`, `last_unseen_event`, the drain loop
    # that fills them and two accessors. The refusal itself -- W3C SCXML 3.13,
    # an event delivered to a machine that has already stopped -- is semantics
    # and must stay. The counters are exactly the kind of thing
    # `no_macrostep_diagnostics` exists to switch off, and this image ALREADY
    # sets that flag (Round 1955) and grew anyway, because the new report is not
    # behind it. SCE is read-only from this workspace, so the ask is recorded
    # rather than made here.
    #
    # THE FIGURES ARE THE HOSTED ONES, cross-checked against Round 1955's
    # delta method rather than chosen over it: hosted run `32613481018` reads
    # 55620 / 55604, and baseline+local-delta gives 55164+464 = 55628 and
    # 55268+332 = 55600. The two methods agree within 8 B / 4 B. The hosted
    # absolute wins because the hosted job is the gate that blocks main.
    #
    # NOTE -- THE M3 SPREAD FLIPPED SIGN. The note above records this host reading
    # 4 B UNDER CI on M3; it now reads 4 B OVER (55624 vs 55620). M4F is 40 B
    # under against a recorded 36. So the spread is jitter with a magnitude,
    # not a fixed offset -- do not subtract it as a constant.
    #
    # NOTE -- bss reads 272276 on this host and 272268 hosted, on BOTH pins. That is
    # a toolchain term, not drift: it does not move across the bump, so the
    # INFO-axis `+8` a local run prints is this host's newlib, not a regression.
    # Old: 55164/55268 (Round 1955).
    #
    # Round 2452 -- REBASED, and the bytes are ATTRIBUTED rather than absorbed.
    # This artifact held hosted Layer Q red for the whole of open-debt item
    # 695's fourteen-run window; Q.6 BOOTS this same feature set on all three
    # mps2 machines and passed in every one of those runs, so the footprint
    # gate was the only thing red and the code was never in question.
    #
    # THE SCE PIN IS NOT THE CAUSE, which is worth stating first because every
    # rebase above but two blamed one and three pins moved in this window
    # (85c44780 -> 084dfdbf47, 01455e64 -> 4fd846df76, 81b8fc7a -> d3db11c415).
    # `vendor/lwip` did not move at all across the window. Measured, not
    # assumed: at cab985a9 -- AFTER all three bumps -- this bin reads 55640
    # against the 55620 above, i.e. +20, and the three pins together cost ~0.
    # The prior was the strong one and the number refuted it.
    #
    # WHEN, by rebuilding the bin at waypoints in ONE detached worktree (same
    # path throughout, so the path-derived term above is held constant; rustc
    # 1.97.0; thumbv7m, which is the axis the bisect ran on):
    #
    #   | cab985a9  2026-08-28  after all 3 SCE pins |   55640 |   +20 |
    #   | eb86598a  2026-09-04                       |   55700 |   +80 |
    #   | dbc37215  2026-09-06                       |   55600 |   -20 |
    #   | c69f7de4  2026-09-07                       |   55792 |  +172 |
    #   | 67900182  2026-09-07  multicast per-peer   |   56324 |  +704 |
    #   | 7cd5d4a2  2026-09-08  HEAD                 |   56520 |  +900 |
    #
    # So the band held until 2026-09-07 and ONE commit spends more than twice
    # it: 67900182 (R2417, "multicast negotiates the protocol level per peer")
    # is +532 on its own. Note the `-20` row in particular -- the accretion
    # between the pin and 09-07 is churn inside the band in BOTH directions,
    # not a slow leak anyone failed to notice.
    #
    # Nothing before cab985a9 was rebuilt, and the reason is a defect this tree
    # already fixed: at the Round 2047 pin, `lwip-sys`'s bindgen half passed
    # clang a `-none-eabi` triple without `-ffreestanding`, so it landed on the
    # host's glibc `stdint.h` and died with seven `unknown type name` errors
    # against a correct lwIP header. cab985a9 is that fix, and it is therefore
    # the oldest commit in this window that BUILDS here. It is also why the
    # window's low end is a measurement rather than the pinned literal.
    #
    # WHERE THE BYTES LANDED, by per-symbol ELF diff (`arm-none-eabi-nm -S`,
    # `t`/`T` only) of the cab985a9 and HEAD builds -- total 50272 -> 51060 =
    # +788 against a +880 section delta, the rest being padding:
    #
    #   -1386  __cortex_m_rt_main -- THE ABSORBER, per the warning above; its
    #          delta is not its own cost and here it is NEGATIVE because code
    #          left it for the two new out-of-line symbols underneath
    #   +1248  CoopRuntime<SystickClockRef>::run_until_idle   (NEW)
    #    +348  wz_runtime_coop::reassembly_rx::mcu_reassembly (NEW)
    #    -208  __aeabi_memclr, which went away
    #    +168  multicast_dispatch::PeerSlot::new              (NEW)
    #     +98  reassembly_dispatch::apply_chain_boundary_markers (NEW)
    #     +82  multicast_dispatch::MulticastDispatcher::clear_peers_if_stopped
    #          (the peer-table release it was is `session_duties` today)
    #     +62  multicast_tx::multicast_tx_emit
    #     +60  inbound::decode_oam
    #     +50  handshake_encode::encode_close -- R2450's `#[inline(never)]`,
    #          already attributed there (+36 section on both axes); it is a
    #          symbol at all only because that round made it one
    #     +46  multicast_join::encode_join
    #     +46  multicast_dispatch::PeerSlot::evict
    #     +42  drop_glue::<ReassemblyDispatcher<4, 4096>>
    #     +38  multicast_dispatch::abort_peer_chains::<4, 4096, HeapStaging>
    #     +34  inbound::parse_inbound_consuming
    #     -32  RawVec<Vec<u8>>::grow_one, which went away
    #     +28  reassembly_dispatch::ReassemblyDispatcher::find_active
    #     +28  wz_lwip_any_link_up (NEW -- b154aa4a, a face losing its link)
    #     +18  ext_chain::decode_ext_chain
    #
    # AND THE ISOLATED DIFF FOR 67900182 CORRECTS A NAME-BASED READING OF THAT
    # TABLE, which is why it was measured separately (c69f7de4 -> 67900182,
    # total 50394 -> 50866 = +472 against a +532 section delta):
    #
    #    +416  __cortex_m_rt_main -- the absorber again; the negotiation is
    #          inlined into main, so ITS +416 is where 67900182's cost sits
    #     +46  multicast_join::encode_join -- the beacon now spells a patch
    #          level, the same extension R2449 re-derived the dissect pin from
    #      +6  PeerSlot::evict
    #      +4  PeerSlot::new
    #
    # `PeerSlot::new` and `::evict` ALREADY EXISTED at c69f7de4 (164 B and
    # 40 B) and 67900182 adds 4 B and 6 B to them. Reading the whole-window
    # table by symbol NAME would have charged this commit the per-peer slot it
    # merely grew, and the isolated pair is what says otherwise.
    #
    # NOT A LEAK, and the axes say so independently of the names: `data` is 4
    # on both sides and `bss` is 272268 hosted on both sides, so nothing new
    # is being retained -- the whole delta is ROM. Every new symbol names a
    # capability that deliberately landed in this window (per-peer multicast
    # negotiation, chain boundary markers, an MCU face that can lose its link,
    # the establishment mandatory bit), and the two largest numbers are the
    # absorber and its callees trading places rather than new work.
    #
    # THE FIGURES ARE THE HOSTED ONES, for the reason Round 2047 gave: the
    # hosted job is the gate that blocks main. Hosted run `34224738327`
    # (`head_sha` 58ed706e, cross-checked against the commit) reads 56528 /
    # 56620. The two commits between that read and HEAD cannot move this bin
    # and were checked rather than assumed -- 786deefa touches `wz-capture`,
    # which is absent from this bin's 76-crate `cargo tree`, and 7cd5d4a2 is
    # store JSON only. This host reads 56516 / 56584 on the same tree, so the
    # spread is +12 / +36 hosted-over-local: the same magnitude the Round 2047
    # note records, and still not a constant to subtract.
    # Old: 55620/55604 (Round 2047).
    # R2808 — IRQ-safe clock cells: same-toolchain text deltas -880 / -888 B,
    # transferred to the hosted baseline (local gcc sits +36 / +8 B).
    # The unused fallback support also removes 2156 B of bss on both targets.
    # R3001 — GREW +228 / +288 B since R2808, and the bytes are NAMED. Hosted
    # runs `36828650264` and `36833892538` read the same 55876 / 56020, so the
    # figure is deterministic, not jitter; the second is 32 B past the band.
    # This host builds R2808's tree (`5607be38`) and `f3855e4d` at text 56064 ->
    # 56304 (+240) under gcc 13.2, the same magnitude as hosted gcc 10.3, and a
    # per-symbol diff of the two ELFs (`arm-none-eabi-nm -S`, hashes stripped;
    # text symbols 50236 -> 50440 = +204, the other 36 B alignment) names it:
    #   +154  __cortex_m_rt_main -- the absorber: callees inline into main, so
    #         its figure is where the window's other changes sit
    #    +88  MulticastDispatcher::peer_zid_by_src (NEW, f0728bcd: the drive
    #         loop records where upstream counts)
    #    +78  wz_link_lwip::send_datagram (NEW, 5a0b6367: a UDP send gives back
    #         the pbuf it allocated), against -108 for the send_to it replaced
    #    +64  wz_mcu_multicast_e2e::params (f5079cb9, the only commit of the
    #         window in the e2e crate)
    #   -124  multicast_tx_emit -- shrank when the transmit task took the lanes
    #    +32  RawVec<Vec<u8>>::grow_one (NEW)
    #    +30  InboundFrame drop glue (694201ef: a frame is the buffer it was
    #         read into)
    # NOT A LEAK: `data` is 4 and `bss` is flat across the pair, so nothing new
    # is retained and the whole delta is ROM, and every named symbol is a
    # capability or a correction that deliberately landed in the window.
    # THE FIGURES ARE THE HOSTED ONES, as Round 2047 settled: the hosted job is
    # the gate that blocks main. thumbv7m rises too, though it was inside the
    # band at +228, so the next commit does not start with 28 B of headroom.
    # Old: 55648/55732 (R2808).
    # R3009 — GREW +8056 / +7904 B since R3001, and the bytes are NAMED. Two
    # changes moved it, built apart on this host (gcc 13.2, the normalised
    # flags): the SCE pin bump `d3db11c415` -> `9111a8535f` alone reads 62232 /
    # 62292 (+6356 / +6272 on thumbv7m / thumbv7em), and the Put payload layout
    # on top of it reads 63932 / 63924 (+1700 / +1632). The old tree, rebuilt
    # here, reads 55872 on thumbv7m against the hosted 55876, so the two hosts
    # agree to 4 B and the local figure is a fair stand-in until a hosted run
    # reads the new one.
    # A per-symbol diff of the old and new thumbv7m ELFs (`arm-none-eabi-nm -S`,
    # hashes stripped; text and rodata symbols +7582, the rest alignment and
    # unnamed sections) groups the growth as:
    #  +5264  sce_rust_runtime: the engine's microstep procedures
    #         (`select_transitions` +884/+826, `microstep`, `enter_states`,
    #         `compute_exit_set`, `sort_in_exit_order`), generic over the
    #         policy and so instantiated once for each of the three statecharts
    #         this bin carries (`reassembly_slot`, `multicast_peer`,
    #         `session_fsm_multicast`). The pin moved Appendix D's selection and
    #         entry/exit procedures out of generated code and into the runtime.
    #  +1408  the Put codec: `try_into_owned_in` +518, `decode` +350, `encode`
    #         +252, `try_as_borrowed` +188 -- the sliced payload layout that a
    #         shared-memory Put needs, carried by a bin that never sends one
    #   +542  wz_session_core and the app (the parse and emit paths that call
    #         those codecs, the statechart policies' own methods)
    #   +258  anonymous rodata
    # NOT A LEAK: `data` is 4 and `bss` moves by 8, so the delta is ROM. It is
    # not free either: the Put layout is 21% of it and is paid by every bin
    # that links the Put codec, whatever its host.
    # Old: 55876/56020 (R3001).
    # R3034 -- GREW +264 / +100 B since R3009 on the hosted run for `2af818e9`
    # (`37168871935`, thumbv7m 64196, 8 B past the band; thumbv7em 64024 inside it),
    # and the bytes are the PIN's, not the Put codec's. Built apart on this host
    # (gcc 13.2, the normalised flags), thumbv7m text: the previous green tree
    # (`3a17842e`) 64048, the same tree with only the SCE pin moved `9111a8535f`
    # -> `6d7c7b6f65` (162 SCE commits) 64192, and the pushed tree 64192 -- so the
    # Put codec's new chain identifier (`entry-id-except`, the codec now compares
    # the entry header's low seven bits with 0x12 where it compared four bits with
    # 2) costs 0 B in this bin. The old tree reads 64048 against the hosted 64056,
    # and the pushed tree 64192 against 64196, so the hosts agree to 4-8 B and the
    # +144 local is the +140 hosted.
    # A per-symbol diff of the old-pin and new-pin thumbv7m ELFs (`arm-none-eabi-nm
    # -S`, hashes stripped; 32 symbols moved, net +138, the rest alignment) names it:
    #   +102  sce_rust_runtime::engine::Engine, once per statechart this bin carries
    #         (`session_fsm_multicast` +48, `reassembly_slot` +30, `multicast_peer`
    #         +24): the microstep procedures the pin keeps growing, the same
    #         instantiations R3009 charged +5264 to
    #    +18  __cortex_m_rt_main -- the absorber, where the pin's other changes sit
    #    +12  wz_runtime_coop::reassembly_rx::mcu_reassembly
    #     +6  PeerSlot::new
    # and the rest is anonymous rodata and switch tables that changed only their
    # content hash (they appear NEW and GONE at the same size, net zero).
    # NOT A LEAK: `data` is 4 and `bss` moves by 8, so the delta is ROM. The change
    # that follows this one in the same push, the receive path handing a Sample
    # the frame it arrived in, builds at 64180 here, 12 B under the pushed tree,
    # so it is not part of this figure and the headroom is the pin's alone.
    # Old: 63932/63924 (R3009).
    # R3170 -- GREW +1456 / +1420 B (thumbv7m 65652, thumbv7em 65444), read first on
    # the hosted run for `bc74c777` (thumbv7m 65656, 4 B above this host's figure, the
    # known residual). The bytes are the transmit buffer SEAM's, and this image does
    # not use the seam. Built apart on this host (gcc 13.2, the normalised flags),
    # thumbv7m text: the last green tree (`cb9b4bb8`) 64172, and the tree that
    # carries the seam and everything after it 65652; the receive-in-place, writer
    # pool and lowlatency work that follow it in the same push add 0 B here, because
    # this bin links none of them.
    # A per-symbol diff of the two thumbv7m ELFs (`arm-none-eabi-nm -S`, hashes
    # stripped, text symbols; added 1544, gone 616, resized +496) names it:
    #   +388  MsgPut::encode  442 -> 830 over the new `TxSink` instead of `VecSink`
    #   +128  ExtEntry::encode 112 -> 240, +140 Timestamp::encode 62 -> 202, likewise
    #   +114  `TxSink::write_vle_inner` 148, against 34 for the `VecSink` one it replaced
    #   +540  wz_session_core::multicast_tx::multicast_tx_emit, which inlines the
    #         heavier calls
    # The cause is that the payload encoders are written once against an object-safe
    # `TxBuf` (so a heap vector and a link's lent slot are the same to the codec), and
    # every write is now a call through `dyn TxBuf` with its refusal path where a
    # `Vec` push used to inline. No lend code is in this image: its multicast driver
    # never lends, so it pays for a seam it does not use.
    # NOT A LEAK: `data` is 4 and `bss` moves by 8, so the delta is ROM. It is not
    # free either, and the carry is named in the ledger: a sink generic over the
    # buffer, so a profile that only ever writes a `Vec` inlines it as `VecSink` did.
    # Old: 64196/64024 (R3034).
    # RECOVERED, the R3170 carry: DOWN -1308 / -1312 B (thumbv7m 64344, thumbv7em
    # 64132). The seam is now a FEATURE of `wz-session-core`, `transport-tx-lend`,
    # off by default and on for the AP runtime and the unicast MCU acceptor, so
    # this image builds its encoders over `Vec<u8>` again: a push cannot fail, the
    # codec's `?` after each write folds away, and no lend attempt is compiled.
    # (A sink merely generic over the buffer would not have recovered it: the link
    # a session writes to is a trait object, so the lend attempt stays reachable
    # and both instantiations stay linked. The composition has to say it.)
    # Read with the lane's own build (`run-ci.sh --layer Q`, 52 s) on the tree that
    # carries the feature: thumbv7m 64344 against the 65652 it replaces and the
    # 64172 of the last tree before the seam, so this image is now 172 B above that
    # tree and not 1480. The 172 is NOT attributed: it spans every change between
    # the two trees, and no per-symbol diff of them was taken for this figure.
    # The unicast acceptor image keeps lending (`cargo tree -e features` shows the
    # feature on it and off here) and its three QEMU boots pass.
    # GREW +292 / +324 B over the twelve-branch wave (origin `d332c740`), after
    # the part of it this image does not need was taken back. Hosted run
    # `37992839539` read 65160 / 64980 (+816 / +848, red on both axes). This host
    # (rustc 1.97.0, gcc 13.2.1, the lane's remap flags) builds the same tree at
    # 65156 / 64944, and the bisect is by measurement on it, one target dir:
    #
    #   | commit                                         | M3    | M4F   |
    #   |------------------------------------------------|-------|-------|
    #   | 774019fa the last green tree                   | 64348 | 64136 |
    #   | d02854b3 0d3d6d23 3e78a34a (incl. 58f28aa4)    | 64348 | 64136 |
    #   | c1196386 unknown mandatory ext refuses a batch | 65116 | 64908 |
    #   | d33d12eb (incl. 7edf0c69) group member's zid   | 65156 |     - |
    #   | 068dc793 .. d332c740 (the rest of the wave)    | 65156 | 64944 |
    #   | + identities, not named rows (this change)     | 64632 | 64420 |
    #
    # d02854b3 and 0d3d6d23 leave the ELF byte-identical: the stage announcer is
    # behind `loopback-multicast`, the Q.6 boot build, on purpose. So +768 / +772
    # of the wave is ONE commit, c1196386, and a per-symbol diff of 3e78a34a vs
    # c1196386 (`arm-none-eabi-nm -S`, hashes stripped) names it: .text +280
    # (`refuse_unknown_mandatory_ext` +288, `judge_ext_chain` +270,
    # `reassembled_frame_outcome` +150, `__cortex_m_rt_main` -426, the absorber)
    # and .rodata +488, which was the naming table: the admission rule matched
    # the `(id, M, enc, name)` rows of `ext_name`, so every row it could reach
    # and the extension NAMES they point at (`node_id`, `query_body`,
    # `wire_expr`, ...) were linked into an image that never names one.
    #
    # TAKEN BACK, -524 / -524 B: the rule now reads `ext_name::identities`, a
    # `[u8; N]` projected from the same rows at compile time, so .rodata is 12 B
    # over the last green tree instead of 488, and .text is 48 B smaller still.
    # KEPT, +244 / +248 B: the refusal itself, a message carrying a mandatory
    # extension its reader does not declare is dropped with its batch, as zenoh
    # and zenoh-pico both do; and +40 / +36 B from the rest of the wave, on M3
    # all of it d33d12eb (`peer_zid_by_src` +8, main +32), a multicast member's
    # zid handed to the router. Both are behaviour, so the baseline moves rather
    # than the band.
    # The figures are the hosted reading plus this host's same-tree delta
    # (65160 - 524, 64980 - 524), the method Round 1955 set out. data is 4 and
    # bss 270120 here on every row (hosted 270112, the toolchain term), so the
    # whole delta is ROM. Old: 64344/64132 (the R3170 recovery).
    # GREW +420 / +524 B, and all of it is ONE commit: 838dab8e, which made the
    # synchronous multicast loop's body `MulticastPump::step` so that the same
    # iteration can also run as a task beside a client session (open-debt item
    # 900). Measured on this host (rustc 1.97.0, gcc 13.2.1, the lane's remap
    # flags), one worktree path and one target dir at every row:
    #
    #   | commit                                         | M3    | M4F   |
    #   |------------------------------------------------|-------|-------|
    #   | 619568f5 at this baseline                      | 64632 | 64420 |
    #   | 74354abd (e8b9076a 824a392e) lend, stats guard | 64632 | 64420 |
    #   | 6b6f1474 transmit pool slot (wz-link-lwip)     | 64632 | 64420 |
    #   | d6ac744a (635d030e c3204879 e3a0f870 too)      | 64632 | 64420 |
    #   | 838dab8e the multicast session as a task       | 65052 | 64944 |
    #   | 09cd2967 (5ccec5f4 21bd369d too)               | 65052 | 64944 |
    #
    # Every +0 row is a byte-identical ELF (`cmp`), not only an equal `text`.
    # A per-symbol diff of d6ac744a vs 838dab8e (`arm-none-eabi-nm -S`, hashes
    # stripped) names it: `MulticastPump::with_pass` +666 (NEW; it absorbs
    # `mcu_reassembly` -370 and the bring-up the loop did inline),
    # `__cortex_m_rt_main` +112 / +214 (the absorber: the step over the pump's
    # fields), the pump's drop glue +82 (NEW) against -42 / -38 / -46 for the
    # dispatcher drop glue, `abort_peer_chains` and `PeerSlot::evict` it took in,
    # and `ReassemblyDropReason::from_ingest` +46 moving out of line.
    # NOTHING OF IT IS THE TASK FORM: `multicast_session_task` and
    # `spawn_multicast_session` are generic and this image instantiates neither,
    # and the `ExecutorPass` test costs +0 (with the pass forced to a constant
    # the image reads 65052 again). Two restructurings were measured and refused:
    # forcing `with_pass` inline duplicates the bring-up into both call sites
    # (65320), and one shared step instantiation over `dyn` closures reads 65080.
    # So the bytes are the price of an iteration that can give the thread back,
    # paid by the synchronous loop because it runs the same step: one body for
    # both drivers is what keeps them from drifting, so the baseline moves.
    # DERIVED figures, not a hosted reading: the hosted baseline above plus this
    # host's same-tree delta (64636 + 420, 64456 + 524). data is 4 and bss 270120
    # here on every row, so the whole delta is ROM. Old: 64636/64456.
    #
    # R3308 -- GREW +1240 / +1124 B (hosted reading of `d277eaa2` and `b24bc165`:
    # 66296 / 66104; the runs of `eb7cf703` and before read 65068, +12). It lies
    # inside `eb7cf703..d277eaa2`, the fixed-memory multicast stage (S9), whose
    # `multicast_join` change added a JOIN encode that writes into a slice the caller
    # holds. A per-symbol diff of the two trees on the thumbv7m image (llvm-nm -S,
    # hashes stripped, one toolchain, one host) reads +1126 B of symbols against the
    # hosted +1228; the other 102 B are section padding and alignment, not itemised:
    #   `mcu_multicast_e2e::__cortex_m_rt_main`  +1182  (the image's main grew)
    #   `wz_session_core::multicast_join::encode_join`  -454  (GONE: no standalone copy)
    #   `SliceSink::write_vle_inner` +110, `SliceSink::write_bytes` +66  (NEW)
    #   `__aeabi_memclr4`                        +174  (NEW)
    #   `handshake_encode::encode_close`          -50  (GONE)
    #   and renamed constants that are byte-neutral (+258 and -258, +137 and -137).
    # INTENTIONAL, with the cause read as far as the symbols show it: the stage
    # unified the JOIN framing of the heap and the no-allocator multicast images on
    # one encoder (`encode_join_into`, over a Vec sink on the heap profile and a
    # slice sink on the other), which keeps the two from drifting. The symbol diff
    # shows that the standalone `encode_join` and `encode_close` left the image, the
    # slice sink's writers arrived, and the main function grew by more than the
    # symbols that left; it does not show WHICH inlining decision made main grow
    # by 1182, and no commit of the arc was built on its own, so no single commit
    # is named. data is 4 and bss 270112. Old: 65056/64980.
    #
    # R3387 -- GREW +988 / +932 B. A build host read 67060 / 67044 on the wz-duty
    # branch rebased onto `aef63f203` and 66072 / 66112 on `aef63f203` itself
    # (Layer Q's own run of the branch read 67048 on thumbv7em-hf: 4 B of spread
    # between two builds of one tree). Every commit of the branch that touches the
    # image's crates was built on its own (one host, one toolchain, Layer Q's
    # remap flags), so the growth is named per commit (thumbv7m / thumbv7em-hf):
    #   reassembly slot duties made the cause of their effect   +744 / +752
    #   a duplicate-first chain evicted through slot.evict        +4 /   +4
    #   the multicast peer duties performed from their bodies   +100 /  -24
    #   the multicast session duties performed from their bodies +140 / +200
    # and the keepalive, lease and close-reason commits move it by 0. A per-symbol
    # diff of the two trees on thumbv7m (arm-none-eabi-nm -S, hashes stripped,
    # anonymous constants summed) reads +964 of the +988; the rest is padding:
    #   anonymous constants                                   +328
    #   `mcu_multicast_e2e::__cortex_m_rt_main`               +262
    #   `MulticastDispatcher::session_duties` +126 (NEW),
    #     `clear_peers_if_stopped` -86 (GONE)
    #   `ReassemblyDispatcher::stage` +118, `::abort` +74, `Slot::drive` +66,
    #     `Slot::drive_chunk` +44 (NEW); the slot policy's `Engine::process`
    #     -58 (GONE) and `microstep` -106
    #   `group_drive::perform_link_duties` +76 (NEW), `MulticastPump` +42
    #   the peer and session policies' `enter_states` +38, +36
    #   `<StagingError as Debug>::fmt` +26 (NEW)
    # INTENTIONAL: ADR 0038 holds `Performs` to the body being the cause of the
    # effect, so the duties the Router and the drive loops used to infer from
    # state are now posted by the action bodies and drained (the slot binding's
    # `duties`, the dispatchers' `DutyOutbox`), which is code the image did not
    # have. One part is OWED rather than chosen: the reassembly ingest path
    # asserts its invariants with three `assert!` and three `.expect`, which put
    # their messages (about 220 B, counted in the source, not itemised in the
    # ELF), their panic locations and `StagingError`'s Debug into the image.
    # Open debt item 904 turns them into an ingest outcome and lowers this
    # figure in the same commit. data is 4 and bss 270120 on both trees.
    # Old: 66296/66104.
    #
    # 2026-10-22 -- thumbv7em-hf 67044 -> 67352 (+308 B); thumbv7m is unchanged
    # (67060, read 67064). Between the hosted run of `e08a10799` (67064 / 67080) and
    # the hosted run of `5faf6df4e` (70956 / 71292) the image grew +3892 / +4212 B, and
    # all but about 300 of that was one thing: the five `.expect("... is a constant
    # Nmtoken")` on the state machines' `new_with_session_id`. `expect` formats the
    # `SessionIdRefusal` it is handed, which carries a `char` printed with `{:?}`, so
    # the image linked `<&char as Debug>::fmt` (+986), the Unicode tables behind it
    # (`grapheme_extend` OFFSETS +767, `lookup_slow` +234, SHORT_OFFSET_RUNS +132), the
    # refusal's own Debug and Display, and their anonymous strings (+1535, +844). They
    # came in with the SCE pin that gave the machines a session id (`77304f1c1`). The
    # call sites now go through `constant_session_id::built_under_constant_id`, which
    # drops the refusal unformatted: -3892 B on thumbv7m, -3904 B on thumbv7em-hf by a
    # per-symbol diff of the two images (arm-none-eabi-nm -S, hashes stripped, one host
    # and toolchain, Layer Q's remap flags).
    # What is left is a gap between the two targets that did not exist at `e08a10799`
    # (16 B) and is 288 B in the images measured here: `__cortex_m_rt_main` is 268 B
    # larger on thumbv7em-hf than on thumbv7m; every other difference is a pair of
    # anonymous constants whose hashes differ per target. It was there before the fix
    # (336 B in the hosted run of `e7e31951d`), so it came with the commits between
    # `e08a10799` and `5faf6df4e`, and no commit of them was built on its own, so none
    # is named. It is `main`'s inlining on the hard-float target, the same kind of
    # growth the R3387 note above records for `main` on thumbv7m (+262). The hosted
    # toolchain reads this target +36 B over the local one, inside the band.
    # data is 4 and bss 270120 on both. Old: 67060/67044.
    #
    # 2026-10-22 -- thumbv7m 67060 -> 68156, thumbv7em-hf 67352 -> 68120, from one thing: the
    # SCE pin `9bc5db4ee9` -> `c244f4e171`, which builds the engine in its slot
    # (`Engine::new_in_place`) and keeps its call chain small. The same tree with only the
    # pin moved reads 67276 / 67224 before (Layer Q on `c72a57ef9`, inside the band) and
    # 68156 / 68120 after (+880 / +896 B), and `qemu-demo` does not move (24940 / 24960 on
    # both). The SCE session measured +98 B of text per machine for the in-place constructor
    # and the split frames on its probe; how many machines this image carries was not counted
    # here, so the per-machine figure is the same order and is not a derivation. What the pin buys is stack, not text: the dial path of the fixed client reads
    # 5732 -> 5044 B and the engine's frames 1800 -> 840 B on the kit. data is 4 and bss
    # 270120 on both. Old: 67060/67352.
    #
    # 2026-10-23 -- thumbv7m 68156 -> 69776, thumbv7em-hf 68120 -> 69864, from two features, each
    # attributed by building the tree at the commit with Layer Q's remap flags (one host, one
    # toolchain) and reading this gate. (1) `6c31caba5`, a group carries an interest: the
    # multicast transmit item `MulticastTxItem::Interest` is framed, classified for QoS and counted
    # for stats on this path, +1532 on thumbv7m (the commit before it, `8e77cda07`, reads +0, the
    # commit reads +1532, and `1742ee965` four commits later reads the same). (2) `a256cf133`, the
    # session honours `transport/link/rx/max_message_size`: its reassembler takes the configured
    # bound, +88 on thumbv7m (the tree at `864d052a1` and the hosted run of `3ef516a72` read 69688,
    # the hosted run of `d4dfa8f96` reads 69776, and `a256cf133` is the only commit between them
    # that changes crates, deploy or this script). The hosted runs split thumbv7em-hf the same
    # way, +1636 and +108. Both are feature growth with its code reachable from this image, not a
    # leak. Step 1a of the session lifecycle work (`864d052a1`) and its correction do not move
    # this image: it reads 69688 at that commit and carries no auth extension. data is 4 and bss
    # 270120 on both here (hosted 270112, the toolchain term). The hosted toolchain reads
    # thumbv7em-hf +40 B over this host's figure, inside the band. Old: 68156/68120.
    #
    # 2026-10-25 -- thumbv7m 69776 -> 70172, thumbv7em-hf 69864 -> 70304, from one commit,
    # `77df225a7` (round 3617), which sizes a Push's frame buffer from the message
    # (`frame_encode::push_capacity_hint`) in place of the generated codec's reserve constant
    # (2456 bytes for an eighteen-byte Put). Bisected on the build host by two sessions:
    # thumbv7m reads 69792 at its predecessor `944fad43c` and 70172 at the commit (+380,
    # `frame_encode.rs` +178 and the call sites in `multicast_tx.rs`); Layer Q on the tree after
    # it reads 70172 / 70304 (+396 / +440 over the old figures, one toolchain, rustc 1.97.0 /
    # gcc 13.2.1). It is code that this image reaches (the group send frames every Push through
    # it) and not a leak: the function walks the message's own fields once and is the whole of
    # what lowers a delivered copy's frame buffer from 2.4 KiB to the message's size (router hot
    # path bytes per forward 2939 -> 569 for one subscriber). The alternative, trimming it, would
    # trade the exact upper bound (a slot too small is a refused send on the lend path) for
    # bytes of ROM, and was not taken. data is 4 and bss 270120 on both. Old: 69776/69864.
    #
    # 2026-10-27 -- thumbv7m 70172 -> 68712, thumbv7em-hf 70304 -> 68772, from one change, the SCE
    # pin move `c244f4e171` -> `6dbfa6a521` (a list is typed by its walk marker, the engine's
    # procedures run over bounded buffers sized to each document's state tree). Measured by Layer Q
    # on one build host and one toolchain (rustc 1.97.0 / gcc 13.2.1) at the commit before the pin
    # (`fbbdc7098`: 70128 / 70272) and at the pin (68712 / 68772): -1416 / -1500, a SHRINK, which
    # this gate also refuses because its band is symmetric. The `qemu-demo` figures of the same two
    # builds are identical, so the change is in what the multicast profile links, not in the lwIP
    # floor. The hosted read of the commit before the pin (run `40405271962`, `65d07530d`) is
    # 70132 / 70304, +4 / +32 over this host, so the hosted figure for the pin is expected near
    # 68716 / 68804, inside the band. The figures here are this host's; the next hosted read
    # corrects them if it differs by more than the usual spread. data is 4 and bss 270120 on both.
    # Old: 70172/70304.
    #
    # 2026-10-30 -- thumbv7m 68712 -> 68952, thumbv7em-hf 68772 -> 69000, read by Layer Q on one
    # build host (rustc 1.97.0 / gcc 13.2.1) on the tree of round 3939. The hosted runs read
    # thumbv7em-hf 69036 from round 3908 (`078dd714a`) on and 69032 at `017e3c711`, +264 / +260,
    # past the band, while this host read +228 on the same code: the hosted toolchain's usual
    # +32 to +40 over this host is what took it out. The growth arrived with the code of
    # 2026-10-28 and 2026-10-29 that every session build links (the resource snapshot's message
    # spacing in each session, the received chain and the session bundle written in place) and
    # is not attributed to one commit; it is code this image reaches, not a leak. data is 4 and
    # bss 270120 on both. Old: 68712/68772.
    #
    # 2026-10-30 -- thumbv7m 68952 -> 72852, thumbv7em-hf 69000 -> 72900 (+3900 / +3900), read by
    # Layer Q on one build host (rustc 1.97.0 / gcc 13.2.1) at the SCE pin 6ba84c3f37, from the
    # image built at the commit before the pin moves (68956 / 69000 there) and at the pins
    # since: b1ede72108 read 76232 / 76248, fb038af604 read 73272 / 73280 and 6ba84c3f37 reads
    # 72852 / 72900. All of it is the pins', none of it a change of this tree's own code: the
    # generated encoders write
    # through a `write_source` that is built once for each sink (a counting sink and the
    # transmit sink) where `encode` was built once, the encode of a codec that may refuse is a
    # `Result`, and the machines' engine code (`microstep`, `Turn`) is shared and not generic
    # over the policy, which took about 4 KB out. The largest symbols that grew are
    # `multicast_tx_emit` (2938 -> 3734 at the first pin) and the two `MsgPut::write_source`
    # (782 and 608). data is 4 and bss 270120 on both. Old: 68952/69000.
    #
    # 2026-10-31 -- thumbv7m 72852 -> 71812, thumbv7em-hf 72900 -> 71828 (-1040 / -1072), read by
    # Layer Q on one build host (rustc 1.97.0 / gcc 13.2.1) at main's 09b20b7ff4, whose SCE pin is
    # b2ff4da1cb (6ba84c3f37 before it). The fall is between those two readings and is not
    # separated further: the commits between them are the pin move and the kit's, and the kit's
    # code is not linked into this image. data is 4 and bss 270120 on both. Old: 72852/72900.
    #
    # 2026-10-31 -- thumbv7m 71812 -> 71556, thumbv7em-hf 71828 -> 71592 (-256 / -236), read by
    # Layer Q on one build host (rustc 1.97.0 / gcc 13.2.1) at the SCE pin 11e90bcd77 (98803c0bc8
    # before it), the one the codec of an unknown tag moved: a default arm holds a tag type that
    # admits only its own values (docs/adr/0065 section 6, R3), so a codec whose only refusal was
    # that tag no longer counts before it writes. In this image `MsgPut::write_source` reads 770
    # bytes for the counting sink (782 before) and 606 for the transmit sink (608), and
    # `multicast_tx_emit` 3676 (3734 at an earlier pin). The codecs that hold a wireexpr or a
    # chain keep their count until the list bounds and the gate normal form land in the SCE
    # tree. data is 4 and bss 270120 on both. Old: 71812/71828.
    #
    # 2026-10-31 -- thumbv7m 71556 -> 71148, thumbv7em-hf 71592 -> 71228 (-408 / -364), read by
    # hosted Layer Q on run 41140796607 (main's c27afce985, the same SCE pin 11e90bcd77), whose
    # bss is 270112 against 270120 above: the two readings were on different machines, and the
    # hosted one is the one that grades. The size is not attributed to a commit. Old: 71556/71592.
    #
    # 2026-11-02 -- thumbv7m 71148 -> 72296, thumbv7em-hf 71228 -> 72436 (+1148 / +1208), read by
    # hosted Layer Q on run 41411911409 (main's 55df79c930). BISECTED on the build hosts for
    # thumbv7m (`size` of the built image, whose bss is 270120 against 270112 hosted): 71948 at
    # `8e37dda152`, 71952 at `c4e9a65195` (the link admission, +4), 71956 at `da222d0afb` and at
    # `81e87c37f5` (the dial of a refused link, +0), and 72292 at the head (+336). So about 800 of
    # the growth was there before 11-01 12:04 and is not attributed to a commit; the Frame
    # read in place (`c7afd33520`, `0a522369e2`) and the SCE pin moves of the day are what the head
    # has over `81e87c37f5`, and the share of each is not separated. data is 4 and bss 270112 on
    # both. Old: 71148/71228.
    #
    # 2026-11-03 -- thumbv7m 72296 -> 77848, thumbv7em-hf 72436 -> 77720 (+5552 / +5284), read by
    # Layer Q on one build host (rustc 1.97.0 / gcc 13.2.1) at main's d7dc86a826 (SCE pin
    # 9619440966) and, to the byte, on a tree that adds only zero-sized fields, so the growth is
    # not that tree's. The qemu-demo image moved by +36 to +64 over the same pins, so the growth
    # is in what only this image links, and the pins since 5a1145e4d0 (gated fields grouped,
    # flags as arms, bounds at wire width, values at a profile) are what moved between the
    # readings. Which symbols grew, and the share of each pin, are not separated, and the reading
    # is a build host's, not the hosted one that grades; a hosted reading that differs moves this
    # again. data is 4 and bss 270120 on both. Old:
    # 72296/72436.
    #
    # 2026-11-05 -- thumbv7m 77848 -> 74160, thumbv7em-hf 77720 -> 74216 (-3688 / -3504). Hosted
    # Layer Q read 73628 / 73760 on run 41974391826 (main's 9cd2d9499f, the tree of ledger round
    # 4254), -4220 / -3960 over the figures above, and failed the gate on both. The figures above
    # were a build host's reading, and that host reads this image 1364 / 1332 bytes higher than
    # hosted at that very tree (74992 / 75092 against 73628 / 73760, the same rustc 1.97.0 and a
    # gcc 13.2.1 of another build, so the lwIP C is what differs), which is most of the gap: on the
    # build host the image fell 2856 / 2628 from the figures above to 9cd2d9499f, across the SCE pin
    # moves since (the one-pass decode at 07cb8c5020 among them), and the share of each pin is not
    # separated. Since 9cd2d9499f the build host reads +532 / +456 (74992 -> 75524
    # and 75092 -> 75548): +232 / +228 at the SCE pin 0907db47a2 (reserved Rust destinations,
    # `900984dbf2`) and +300 / +228 at `2274c65e57` (a record read in the lent form at the heap's
    # capacity); the pin d7de4b6858 and the lent Response read as its view moved nothing in this
    # image, and no C changed between the readings, so the host's offset holds. The figures here
    # are therefore the hosted readings plus that growth (73628 + 532, 73760 + 456), a prediction
    # of the hosted reading and not one: a hosted reading that differs moves this again. data is 4
    # and bss 270112 hosted (270120 on the build host) on both. Old: 77848/77720.
    #
    # 2026-11-17 -- thumbv7m 74160 -> 78276, thumbv7em-hf 74216 -> 78260 (+4116 / +4044). Hosted
    # Layer Q read main's 0a230c587c at 82328 / 82544 (run 43825703285, gcc 10.3.1) and failed
    # the gate on both, +8168 / +8328 over the figures above: growth main shipped while hosted C0
    # stopped every run at Layer 0, so no reading graded it. A build host (rustc 1.97.0, gcc
    # 13.2.1; pc2 and pc5 agree to the byte) reads main at 83064 / 83248, so its offset over
    # hosted is +736 / +704 here, and reads the 8e integration branch at 79012 / 78964, -4052 /
    # -4284 under main. The figures here are main's hosted readings plus that difference, a
    # prediction of the hosted reading and not one: a hosted reading that differs moves this
    # again. By symbol on the build host, against main, nothing grew and the branch dropped
    # 3790 B of text: hashbrown and foldhash 1754 (the peer table's hash index that no
    # multicast build reads, now a fixed table on the MCU), `multicast_dispatch` 792,
    # `mcu_multicast_e2e` 594, `multicast_peer_rows` 410, compiler memset/memmove 232,
    # `group_drive` 8. What main grew by over the old figures was not separated by symbol at
    # its reading; the ledger round that lands this records it as main's. data is 4 on both;
    # bss reads 270112 hosted by the same offset (270120 on the build host). Old: 74160/74216.
    #
    # 2026-11-22 -- thumbv7m 78276 -> 84112, thumbv7em-hf 78260 -> 84300 (+5836 / +6040), read by
    # hosted Layer Q on run 44895098050 (main's c72460b30) and failed the gate there and on every
    # run since 0c7aa853b. BISECTED on one build host (thumbv7m, its own offset over hosted):
    # 79076 at 589a8884c, 79172 at the SCE pin 99e9dbb81 (+96), 79076 at 68888eca7, and 85320 at
    # 23da5b6a2, the landing of a multicast group's send stage (967dbc4e4 and the commits with
    # it). By symbol across that merge the text grew 5606 B: GroupTxStage::push_held +2280 (new),
    # StageQueue::wait_for_room +600 and ::enqueue +156 (new), the Frame envelope of push and
    # interest +830, build_fragment_wire +288, multicast_tx_bytes +398, rt_main +788, the stage's
    # VecDeque and Rc +684, against multicast_tx_emit -1190. Every new symbol is the stage the
    # landing meant to add, and data and bss are flat, so this is ROM for a feature, not a leak.
    # On build host hkl002 main's 7de14394c reads byte-equal to c72460b30 (84892 / 85048), so the
    # figures here are the hosted readings themselves. Old: 78276/78260.
    #
    # 2026-11-22 -- thumbv7m 84112 -> 84480 (+368), read by the fleet's Layer Q preflight of the
    # branch that makes the cooperative engine heap-free, past the band; thumbv7em-hf was not read
    # out of its band there and stays. The growth is the group receive of that branch: a group
    # datagram's messages read where they lie on a lending heap (25a67b9e0) and the state that
    # resumes one the holder had no room for (b78f3887e), the same work that grows the session
    # slot by 8 bytes (deploy/session_slot_bytes.json). It is not split by symbol at this reading,
    # and the reading host's offset over hosted is not established: a hosted reading that differs
    # moves this again. data and bss were not read out of their bands. Old: 84112.
    #
    # 2026-11-22 -- thumbv7m 84480 -> 85116 (+636), thumbv7em-hf 84300 -> 85152 (+852), read by
    # the fleet's second Layer Q preflight of the same branch (b15fa99ef), past the band on both.
    # The growth is the group's send and receive of that branch: a group put written on the
    # thread that puts it through the stage the face and the task share, with a batch window that
    # holds puts until a flush, an express put or a stop (3c80bbe54), and the receive commits with
    # it (0f398e8a7, a19c9b15e); thumbv7em-hf also carries the receive growth of the reading above
    # (25a67b9e0, b78f3887e), which was inside its band then. It is not split by symbol at this
    # reading, and the reading host's offset over hosted is not established: a hosted reading that
    # differs moves this again. data and bss were not read out of their bands. Old: 84480/84300.
    #
    # 2026-12-04 -- thumbv7m 85116 -> 60976, thumbv7em-hf 85152 -> 60948, read by Layer Q of the
    # tree that links the image with rust-lld's identical code folding (its build.rs,
    # docs/design/icf-link-folding.md section 10), merged onto main (rustc 1.97.0, gcc 13.2.1).
    # Two terms. The fold takes 540 / 552, the difference the main session read at 027519cb22
    # with and without it (61388 / 61440 unfolded). The rest, about 23.6 KB, is main's shrinkage
    # after the 2026-11-22 reading: no row followed it, so Q.5 read main out of its band from
    # then on. It is not split by commit; the changes to the paths this image links in that span
    # include the standalone multicast emit deleted (afb27937ca), a frame's outcome holding no
    # owned records (917a285666), a group's owned replies queued as sends (9091698cb3) and the
    # no-heap tables keeping one body per operation. data reads 4; bss reads 270120, +8 (INFO).
    # Old: 85116/85152.
    #
    # 2026-12-11 -- thumbv7m 60976 -> 59884 (-1092), thumbv7em-hf 60948 -> 59900 (-1048), read by
    # Layer Q at main (de42310a00, both targets) and on build host pc6 at q-noheap-probe-1211's
    # e4e79e1e9a (thumbv7m, the same 59884; the run stopped before thumbv7em-hf), rustc 1.100.0 and
    # gcc 13.2.1, so that branch's commits do not move it. Two terms. Hosted run
    # 48540162073 at 66025eb6bf (rustc 1.97.0) read 60188 / 60320: -788 / -628 is main's code
    # after ff3b2724d1. The rest, -304 / -420, came between 66025eb6bf and de42310a00, which hold
    # the pin to rust 1.100.0 (4ce85799ad) and that day's code; the two were not separated, and
    # neither term is split by commit or symbol. data reads 4; bss reads 270120 (INFO).
    # Old: 60976/60948.
    #
    # 2026-12-11 -- thumbv7m 59884 -> 60212 (+328), thumbv7em-hf 59900 -> 60132 (+232), read by
    # Layer Q of q-noheap-probe-1211 at f02c3eda92 (origin/main 6b77a485e6 merged; rustc 1.100.0,
    # gcc 13.2.1). The growth is main's: the image built at the branch before the merge
    # (a4268c43ca) and after it on one host, attributed by scripts/lib/footprint_attribution.py,
    # is +384 B of text over all symbols, of which +322 are two new functions of d14bf67071
    # (a zenoh group member kept as its JOIN admitted it): MulticastDispatcher::judge_rejoin +178
    # and multicast_join::judge_join +144; the rest is depart +28, walk_records +26, read_head
    # +20, fragment_head_in_place +16 against the reassembly walk -52 and read_folded -20.
    # data reads 4; bss reads 270120 (INFO). Old: 59884/59900.
    #
    # 2026-12-13 -- thumbv7m 60212 -> 59012 (-1200), thumbv7em-hf 60132 -> 58972 (-1160), read by
    # Layer Q at 3c8e26eb8d, the tree that tells a group member's return after a gap by the row it
    # left. Layer Q at its base 588b5c261c reads 59016 / 58960, so -1196 / -1172 is main's, between
    # the reading above and that base, and -4 / +12 is that change's. The same rustc 1.100.0 and
    # gcc 13.2.1 read both; neither term is split by commit or symbol. data reads 4; bss reads
    # 270112 in both (INFO). Old: 60212/60132.
    ["thumbv7m-none-eabi"]=59012
    ["thumbv7em-none-eabihf"]=58972
)
# shellcheck disable=SC2034  # resolved through the `declare -n _bt/_bd/_bb`
                            # namerefs in the `case "$artifact"` dispatch below; shellcheck
                            # cannot follow a nameref, so the use is invisible to it.
declare -A BASELINE_MC_DATA=(
    ["thumbv7m-none-eabi"]=4
    ["thumbv7em-none-eabihf"]=4
)
# shellcheck disable=SC2034  # resolved through the `declare -n _bt/_bd/_bb`
                            # namerefs in the `case "$artifact"` dispatch below; shellcheck
                            # cannot follow a nameref, so the use is invisible to it.
declare -A BASELINE_MC_BSS=(
    # 256 KB heap + lwIP/IGMP static pools. INFO-only (HEAP_SIZE-dominated).
    # R311y21 — rebased 270100 -> 272268 (accumulated lwIP/pool drift, matching
    # the §6.7 mps2 bss the R311y20 demo rebase recorded; +4 of it is the
    # wz-mcu-clock AtomicU64 reload counter). INFO axis; co-maintenance rule.
    ["thumbv7m-none-eabi"]=270112
    ["thumbv7em-none-eabihf"]=270112
)

# Per-axis tolerance in bytes. Matches the north-star atomic-feature
# footprint threshold (≥256 bytes ROM reduction = "measurable").
TOLERANCE=256

# ─── argument parsing ──────────────────────────────────────────────
target="${1:-}"
if [[ -z "$target" ]]; then
    echo "check-footprint: usage: $0 <target-triple> [artifact]" >&2
    echo "  artifact: qemu-demo (default) | multicast-e2e" >&2
    exit 2
fi

# Select the artifact: which binary to size + which baseline table to gate
# against. `qemu-demo` (default) preserves the original single-artifact
# behaviour (the Q.3 lane calls `check-footprint.sh <target>`); `multicast-e2e`
# gates the R311mi multicast footprint bin. namerefs point _bt/_bd/_bb at the
# chosen baseline tables so the measure + gate logic below stays artifact-
# agnostic.
artifact="${2:-qemu-demo}"
case "$artifact" in
    qemu-demo)
        bin="$WZ_ARTIFACTS/deploy/mcu-qemu-demo/target/${target}/release/mcu-qemu-demo"
        declare -n _bt=BASELINE_TEXT _bd=BASELINE_DATA _bb=BASELINE_BSS
        baseline_anchor="§6.7 preset-cortex-m4-default caveat (a)/(b)"
        ;;
    multicast-e2e)
        bin="$WZ_ARTIFACTS/deploy/mcu-multicast-e2e/target/${target}/release/mcu-multicast-e2e"
        declare -n _bt=BASELINE_MC_TEXT _bd=BASELINE_MC_DATA _bb=BASELINE_MC_BSS
        baseline_anchor="the R311mi multicast footprint ledger entry"
        ;;
    *)
        echo "check-footprint: unknown artifact '$artifact'" \
             "(qemu-demo | multicast-e2e)" >&2
        exit 2
        ;;
esac

if [[ -z "${_bt[$target]:-}" ]]; then
    echo "check-footprint: no $artifact baseline for target '$target'" >&2
    echo "  add baseline to scripts/check-footprint.sh + matching caveat" \
         "to $baseline_anchor in the same Round entry" >&2
    exit 2
fi

# ─── prerequisite tooling + binary ─────────────────────────────────
#
# R311y274 — WZ_Q_REQUIRE escalates a prerequisite SKIP to a FAIL, mirroring
# WZ_Z_REQUIRE / WZ_QZ_REQUIRE. On the hosted mcu job the toolchain + binutils
# are PROVISIONED, so a missing binary or missing `size` is a provisioning
# regression, not a legitimate host-lacks-the-tool skip — and this gate is the
# whole subject of R311y267, so it must not be the one lane whose SKIP is green.
# Off (a dev host without the cross toolchain) it stays a soft SKIP.
if [[ ! -f "$bin" ]]; then
    if [[ -n "${WZ_Q_REQUIRE:-}" ]]; then
        echo "  footprint[$artifact] $target FAIL — required (WZ_Q_REQUIRE set)" \
             "but binary missing: $bin" >&2
        exit 1
    fi
    echo "  footprint SKIP (binary missing: $bin)"
    exit 0
fi
if ! command -v arm-none-eabi-size >/dev/null 2>&1; then
    if [[ -n "${WZ_Q_REQUIRE:-}" ]]; then
        echo "  footprint[$artifact] $target FAIL — required (WZ_Q_REQUIRE set)" \
             "but arm-none-eabi-size not on PATH" >&2
        exit 1
    fi
    echo "  footprint SKIP (arm-none-eabi-size not on PATH;" \
         "install binutils-arm-none-eabi)"
    exit 0
fi

# ─── path-normalisation gate (the measurement's precondition) ───────
#
# rustc embeds ABSOLUTE build paths in the binary (panic `Location` strings for
# local crates, cargo registry source paths for dependencies). They land in
# .rodata, and the berkeley `size` format counts .rodata inside its `text`
# column — so a binary built without --remap-path-prefix has a `text` that
# partly measures THE LENGTH OF ITS OWN BUILD DIRECTORY PATH. The same commit
# and rustc measured 50964 / 51164 / 51344 on mcu-multicast-e2e depending only
# on where it was built (a container, this dev host, the CI runner): a 380 B
# spread against a +/-256 B band, and the reason Layer Q sat red on hosted CI
# for ~20 pushes while the local pre-push run-ci stayed green.
#
# run-ci.sh Layer Q exports footprint_remap_rustflags() for every MCU build.
# This gate re-asserts the property on the ARTIFACT so the two cannot drift: a
# binary built outside that path (a bare `cargo build`, a future lane that
# forgets the export) FAILS here rather than being silently measured against a
# baseline it is not comparable to. A SKIP would be green — hence a FAIL.
#
# The judgment is scripts/lib/build_normalization.py's, the rule that made the
# flags, so the prefixes checked here (the checkout, the artifact root when it is
# not the checkout, the cargo home) are the prefixes mapped there. It searches
# the whole file's bytes, which needs no tool that can be absent: R311y274 found
# a gate whose `strings` was off PATH reporting a clean +0 on a binary carrying
# the repo path. A check that could not run is a FAIL here, never a pass.
repo_root="$(git rev-parse --show-toplevel 2>/dev/null || pwd)"
python3 "$(dirname "${BASH_SOURCE[0]}")/lib/build_normalization.py" --check-binary "$bin" \
    --repo-root "$repo_root" --artifacts "$WZ_ARTIFACTS"
purity=$?
if [[ "$purity" -ne 0 && "$purity" -ne 1 ]]; then
    echo "  footprint[$artifact] $target FAIL — the path-purity check could not run" \
         "(exit $purity, its reason above)" >&2
    exit 1
fi
if [[ "$purity" -eq 1 ]]; then
    echo "  footprint[$artifact] $target FAIL — binary embeds absolute build paths" >&2
    echo "    The .rodata path strings make .text depend on WHERE the binary was" >&2
    echo "    built, so this measurement is not comparable to the baseline table." >&2
    echo "    Build the footprint artifacts via 'scripts/run-ci.sh --layer Q'," >&2
    echo "    which exports footprint_remap_rustflags() for exactly this reason." >&2
    exit 1
fi

# ─── measure ───────────────────────────────────────────────────────
# arm-none-eabi-size --format=berkeley output (line 2):
#   text  data  bss  dec  hex  filename
#
# Provenance: the baseline is only meaningful against the toolchain it was
# measured with, so the gate records what it measured with. rustc is pinned by
# rust-toolchain.toml (codegen size drifts across releases — 1.96 -> 1.97 moved
# this binary +48 B); arm-gcc + newlib compile the lwIP C half.
echo "  footprint[$artifact] toolchain: $(rustc --version 2>/dev/null | cut -d' ' -f2)" \
     "/ $(arm-none-eabi-gcc -dumpversion 2>/dev/null)"
read -r meas_text meas_data meas_bss _ < <(
    arm-none-eabi-size --format=berkeley "$bin" \
        | awk 'NR==2 {print $1, $2, $3}'
)

base_text="${_bt[$target]}"
base_data="${_bd[$target]}"
base_bss="${_bb[$target]}"

delta_text=$((meas_text - base_text))
delta_data=$((meas_data - base_data))
delta_bss=$((meas_bss - base_bss))

# Pretty-print with explicit signs so a developer reading the
# Layer Q lane output can see at a glance which axis moved.
fmt_delta() {
    local d="$1"
    if [[ "$d" -ge 0 ]]; then
        echo "+$d"
    else
        echo "$d"
    fi
}

# ─── gate ──────────────────────────────────────────────────────────
fail=0
text_status="OK"
data_status="OK"
if [[ "${delta_text#-}" -gt "$TOLERANCE" ]]; then
    text_status="FAIL"
    fail=1
fi
if [[ "${delta_data#-}" -gt "$TOLERANCE" ]]; then
    data_status="FAIL"
    fail=1
fi

# bss informational-only. ${delta_bss#-} flips sign to absolute for
# display + magnitude comparison if a future gate flips this axis
# from informational to enforcing.
bss_status="INFO"

echo "  footprint[$artifact] $target text=$meas_text ($(fmt_delta $delta_text)) $text_status / data=$meas_data ($(fmt_delta $delta_data)) $data_status / bss=$meas_bss ($(fmt_delta $delta_bss)) $bss_status [tol=±$TOLERANCE]"

if [[ "$fail" -ne 0 ]]; then
    echo "" >&2
    echo "check-footprint: $artifact $target out of band against $baseline_anchor" >&2
    echo "  baseline: text=$base_text data=$base_data bss=$base_bss" >&2
    echo "  measured: text=$meas_text data=$meas_data bss=$meas_bss" >&2
    echo "  tolerance: ±$TOLERANCE bytes per ROM axis" >&2
    echo "" >&2
    echo "If the growth is intentional (new atomic feature, codec," >&2
    echo "  runtime primitive), land a Round N+k entry that:" >&2
    echo "  1. Updates the matching scripts/check-footprint.sh baseline table" >&2
    echo "     (BASELINE_* for qemu-demo, BASELINE_MC_* for multicast-e2e)." >&2
    echo "  2. Updates $baseline_anchor with the new figure + rationale." >&2
    echo "If the growth is unintentional, root-cause the bytes" >&2
    echo "  before landing the change." >&2
    exit 1
fi

exit 0

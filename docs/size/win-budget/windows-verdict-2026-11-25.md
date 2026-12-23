# The Windows all-doors DLL's size rows, 2026-11-25

What the Windows size rows measured on 2026-11-25 (base `16a3f7aeb`), why x86's ratio stood above
x64's, the wz-only doors inside the all-doors DLL, and the rows set up to judge the same features.

## 1. What each Windows row measured

| row or output | profile | stdlib | cargo profile | form | judged |
|---|---|---|---|---|---|
| `pico-release-windows-x64`, `-x86` (`deploy/pico_host_ceiling.json`) | `host-peer-ext` (15 wz-only doors) | no_std (`os-windows`) | `capi-nostd` (abort, fat LTO) | single | yes, on the no_std rows alone |
| the std package's size line | `host-peer-ext` | std | `ship` | single, split | printed only |
| `pico-client-coop-windows` | `engine-coop,link-udp` | std | `ship` | - | printed only |
| `pico-client-coop-nostd-windows` | `os-windows,link-udp` | no_std | `capi-nostd` | - | printed only |

`scripts/lib/pico_windows_package.py` `size_facts` refuses any stdlib but no_std or a form but
single; the package job builds no_std, single alone. So the 4.79 (x64) and 5.64 (x86) were the
package form's ratios, and what kept them from a same-feature comparison was not std but the 15
wz-only doors: the zenoh-pico reference takes its switches from the features
(`wz_config.pico_reference`), and a door with no zenoh-pico switch adds bytes to wz's side alone.

## 2. Why x86 reads higher than x64

| | .text | .rdata | .pdata | total |
|---|---:|---:|---:|---:|
| wz x64 | 1,745,000 | 180,346 | 34,404 | 1,959,750 |
| wz x86 | 1,659,059 | 132,656 | - | 1,791,715 |
| zenoh-pico x64 | 283,736 | 100,100 | 25,068 | 409,384 |
| zenoh-pico x86 | 243,537 | 73,722 | - | 317,739 |

Section by section from x64 to x86 the ratio goes 4.7871, 5.0098 (no .pdata), 5.2458 (.rdata at
x86's), 5.6390 (.text at x86's):

1. **.pdata (+0.22):** x86 has no unwind table; it is 6.1% of zenoh-pico's total and 1.8% of wz's.
2. **.rdata (+0.24):** both fall 0.736 times (x64's holds the .xdata unwind data), but it is a larger
   share of zenoh-pico's total (24% against 9%).
3. **.text (+0.39):** zenoh-pico's C falls 0.858 times on x86, wz's Rust 0.951 times. By the
   no_std DLLs' PDBs, 1,442 of the 3,762 functions named alike grow on x86 (+81,514 B) and 2,320
   shrink (-175,900 B). The growth is 64-bit integer arithmetic: on i686 a u64 is two registers
   and a division a call (`_aulldiv`, `_alldiv`, `_aullrem`): `wz_host_sync::monotonic_ns` 136
   to 965, `Instant::elapsed` 184 to 1,039, `RawCondvar::wait_until` 742 to 2,395, the advanced
   subscriber's handlers about +1 KB each; functions named for time, timestamps and sequence numbers
   alone +36,956 B. By crate x86 against x64: `wz_runtime_coop` 1.114, `wz_ext_pubsub` 1.055,
   `wz_host_sync` 1.615, `sce_forge_runtime` 1.266 grow; `wz_session_core` 0.922,
   `wz_capi_coop` 0.956 shrink. The wz-only doors' modules shrink 0.92 times, more than wz as a
   whole (0.944): x86's higher ratio is the u64 arithmetic of the zenoh-pico API's part, not the
   doors. zenoh-pico's reference PDB is not uploaded, so its side was read by section alone.

## 3. The wz-only doors in the all-doors DLL (x64 no_std PDB, by module, a lower bound)

| doors | x64 | x86 |
|---|---:|---:|
| message-payload, instance-key, message-catalog (the .proto toolchain with them) | 248,801 | 227,594 |
| e2e-sender, -receiver, -sender-demux, -supervision | 76,526 | 70,562 |
| replay-cache (segment, replay) | 65,185 | 61,067 |
| config-document, config-policy (json5, the policy document) | 40,336 | 33,221 |
| app-transport | 32,288 | 32,045 |
| device-requires | 17,666 | 11,656 |
| shared-key-ids | 13,138 | 10,931 |
| conformance-digest (sha2) | 12,844 | 11,437 |
| total | 506,784 | 458,513 |

Function bytes alone (not their .rdata or the shared code they pull in). Estimated, not measured:
the same-feature DLL without them about 1.4 MB on x64, ratio about 3.5.

## 4. The rows set up

- `pico-api-windows-x64` and `-x86`, the same-feature judgment: `configs/profiles/host-peer.conf`
  is `host-peer-ext` less the wz-only doors, built as the all-doors DLL is and read against the same
  job's zenoh-pico build.
- `pico-api-windows-<width>-with-<door>`, one a door and a width: the same features and that door,
  so the increment of each door is printed against the same-feature row (zenoh-pico's increment 0).
- `pico-release-windows-*` stays a ratchet that keeps the all-doors DLL from growing.
- std is in no package and has no row.

The all-doors DLL's composition and its first step are `docs/size/win-budget/all-doors-dll-by-crate-2026-11-25.md`.

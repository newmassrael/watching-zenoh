# RSS parity: the main thread's stack and the open's frames of the pico ABI library

Status: design and its first two steps, 2026-12-01, branch `rss-lane-1201` on `dff81b9d55`. The
perf matrix reads arm W (`libwz_capi_pico`, zenoh-pico's preset on the cooperative engine without
`std`) above arm P (zenoh-pico 1.10.2, the same switches) in the resident-set row of every judged
cell. This note reads what the difference is made of, names the largest part's cause in the code,
and lays the structure that removes it. The broader inventory of the resident set is
`docs/c-abi-migration/base-rss.md` and `docs/win-budget/rss.md`; this note adds what moved after
them.

## 1. Readings

The run: `scripts/pico-compare.sh perf` on the Linux host, tree `e359527c85`, `PERF_SMAPS=1`,
tcp and multicast, round trip, batching off. `rss_kib` (peak resident set of a cell's two probe
processes, summed) is W 5,230 to 5,290 KiB against P 4,836 to 4,856 in all 21 judged rows, cost
ratio 1.068 to 1.093, every bootstrap interval above 1.

Per process, the parts the probe reads from `/proc/self/smaps` after its role ran (the tcp round
trip cell, 8 bytes; KiB resident; client and server):

| part | W | P | W - P |
|---|---:|---:|---:|
| main thread's `[stack]` | 140, 144 (the whole mapping) | 24, 28 (of a 140 mapping) | +116, +116 |
| anonymous | 152, 200 | 52, 52 | +100, +148 |
| the library | 552, 552 (text 480 of 480, headers 44) | 428, 428 (text 272, headers 132) | +124, +124 |
| brk heap | 24, 20 | 28, 28 | -4, -8 |
| libc and the loader | 1,852, 1,788 | 1,852, 1,844 | 0, -56 |

What each anonymous mapping of W's is, by its size against the build's facts: the session arena
(`wz_host_sync::pages`, one mapping of the plan's reserved bytes: 156 KiB with 92 resident on the
dialer, 388 with 152 on the listener; zenoh-pico keeps its session in its brk heap); the read
thread's stack (8 MiB mapped, 16 resident, P's executor thread 12); the library's `.bss` past its
last file page (10,632 B by `size -A`, the 4 and 8 KiB mappings after the library's `rw-p`). The
156 KiB mapping is not the `.bss`.

## 2. The cause of the stack: two frames of the open

Read from the measured library (`objdump -d` of the run's `lib-W`, prologues and their probe
loops; `addr2line -i` for the copies):

| function | frame | what is in it |
|---|---:|---|
| `registry::PartsAt::init` | 79,800 B | `FaceTable::made_by` built by value, then copied twice (39,424 and 39,600 B) into its place |
| `CoopEngine::assemble` | 42,568 B | `lent_at: MaybeUninit<SessionLent>` (40,280 B), then moved into the engine's place (40,280 B) |

`assemble` calls `lend_session`, which calls `PartsAt::init`, so the two lie on the stack at
once: 122 KB under `z_open`, every page of it written by the frames' stack probes. The main
thread's `[stack]` is then resident whole (140 KiB) and stays so: VmHWM keeps the peak, and the
pages are not given back.

Both frames are one value. The face table of a build that joins groups held its peers' rows inline
(`PeerRows<GROUP_PEERS, FACE_PLACES>`, `rows: [Option<PeerRow>; PN]`): `GROUP_PEERS` is
`MAX_TASKS` (11 under the preset) times `MAX_GROUP_MEMBERS` (32), 352 rows of 112 B, 39,424 B of
the table's 39,600. `made_by` wrote every row as `None`, whose niche is an all-ones word, so each
page of them was written. The same 39 KB then lay in the engine's place in the arena, written at
the open, about 36 KiB of the arena's resident pages. The rows came with the group's members held
as peer rows of the face table (`43f75c1f5b`, `f42ce86df2`, 2026-12-01); the earlier reading of
the main stack, 40 and 36 KiB (`base-rss.md` section 3), predates them.

## 3. The structure: a table's rows lie apart from the table

Every other table of a lent session holds its rows behind a handle to a span the open lends
(`BoundedVec<T, N, Lent>`), so the value that holds the table is a few words whatever its bound,
and its rows are written as they are taken. The peers' rows of the face table were the one table
inline. The fix makes them the same:

- **R1** (`wz-session-core`). `PeerRows<PN, FN, P>` takes the storage policy; its rows are a
  `BoundedVec<Option<PeerRow>, PN, P>`. `PeerRows::lent` takes them from the open's lender,
  `PeerRows::counted` counts them to be taken at the first peer (on use), and `Default` keeps the
  static and growable policies' own rows. A new peer takes a freed row, else the row past the last
  written, pushed then: the rows past the most peers held at once are never written.
  `FaceTable::made_with` takes the rows. The table is the same value whatever `PN`.
- **R2** (`wz-capi-coop`). The face table of a group build holds `PeerRows<.., RowPolicy>`.
  The plan lays a row `face peers` (`ArenaPart::FacePeers`): `MAX_GROUP_MEMBERS` rows for each
  group the config joins (`ArenaPlan::face_peer_rows`), `FACE_PEER_ROW_BYTES` each, so the rows
  are sized by the session's groups and not by the build's bound of tasks; `PartsAt::init` lends
  them and writes the table with them. An on-use session counts the same rows and takes them at
  its first member.

Measured on a build of the library with the run's features at the default limits (`cargo
build -p wz-capi-pico-lib --profile capi-nostd` with `crates/.cargo/capi-nostd.toml`, then
`objdump -d`; the earlier figures are the run's library, section 2): `PartsAt::init` is 728 B,
from 79,800; `assemble` is 12,120 B, from 42,568, of which its `SessionLent` is 9,832 B at those limits (about 856 B under the preset's, 40,280 less
the 39,424 of the rows). No frame of the library is above 12.2 KB.

Expected, to be read by the run of section 5: the main thread's `[stack]` near the 40 KiB read
before the rows came, about -100 KiB a process; the arena about -36 to -40 KiB a process (the
engine's place 39,424 B smaller, every page of which the open wrote; a member's row is written only
as a member comes). About -270 KiB a cell, W near
4,990 KiB against P's 4,846: still above it.

## 4. What remains, largest first

| part | W - P a process, after R2 (estimate) | the structure | where |
|---|---:|---|---|
| library text | +124 | less code in the run's windows: the run's code together (L1, landed) and less of it (L2) | `base-rss.md` section 5, the size lane |
| session arena | +60 to +110 | rows written when first taken, not at the open (L3) | `base-rss.md` L3 |
| `assemble`'s `SessionLent` | 0 to +4 | the lend written where the engine keeps it, as the parts already are (R3) | `crates/wz-capi-coop/src/engine.rs`, `assemble` |
| read thread's stack | +4 | none planned | |

R3 is a frame of about 1 KB under the preset; it moves the stack by at most one page and is left
for a step of its own. The verdict on the cell is the run's, not this table's.

## 5. The run that reads the steps

Through `bx`, from the repository root:

```
PERF_SMAPS=1 PICO_CMP_PERF_TRANSPORTS=tcp,multicast PICO_CMP_PERF_BATCHING=off \
  PICO_CMP_PERF_WORKLOADS=rtt bash scripts/pico-compare.sh perf 3 8
```

Read `rss_kib` and, per process, `smaps_client` and `smaps_server` of each cell in the run's
`perf.json`: the `[stack]` region, the arena's anonymous region and the library's `r-xp`.

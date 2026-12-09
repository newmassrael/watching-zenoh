# The instructions of one declaration, get and open against zenoh-pico (lane opcost-1209)

Status: design, 2026-12-09, on `origin/main` `a65c97f3d8`. Section 1 is read from one run of
`scripts/pico-compare.sh opprofile` made by the main session on that tree (run
`host-20261209T140137-2745300`: tcp, 8 B, arm W the pico ABI as the size gate's
`pico-client-coop-nostd` ships it, arm P zenoh-pico of the pinned submodule, both peers). Each figure
is the instructions (callgrind `Ir`) of the run of the larger count less the run of the smaller, over
the difference of the counts, so what the two runs share (the open, the lease, the loop) cancels.
Nothing in this note was measured by this lane; each step says the run that decides it.

## 1. The reading

The inclusive instructions of the probe's operation function (`scripts/host-bench/op_probe.c`), per
operation; a declaration is a declare and its undeclare:

| op | W | P | W/P | W in `publish_verdicts` | its calls | W less it | W/P less it |
|---|---:|---:|---:|---:|---:|---:|---:|
| declare-pub | 21,638 | 11,278 | 1.92 | 10,108 | 5.00 | 11,530 | 1.02 |
| declare-sub | 22,934 | 14,264 | 1.61 | 6,340 | 3.00 | 16,594 | 1.16 |
| declare-qbl | 23,088 | 13,853 | 1.67 | 6,340 | 3.00 | 16,748 | 1.21 |
| open | 59,249 | 48,794 | 1.21 | 14,370 | 28.74 | 44,878 | 0.92 |
| get | 15,785 | 11,656 | 1.35 | 252 | 7.00 | 15,533 | 1.33 |

`publish_verdicts` (`crates/wz-capi-coop/src/engine.rs`, `Declarations::publish_verdicts`) is the
walk every hold of the session runs as it lets the lock go when what a write filter's verdict is read
off moved (`VerdictInputs`). A declaration and its undeclaration move the declared epoch in every
hold they take, so each of those holds walks; a get moves nothing a verdict reads, and its seven
holds return at the compare (36 instructions each). Its own instructions, without its callees, are
9,530 of declare-pub's 10,108: about 1,900 a walk, nearly all of it in the function itself.

## 2. The structure that makes the difference

A walk writes a word at every place of the write filters' table, a row's word where a row stands and
`0` where none does (`crates/wz-session-core/src/filter_verdicts.rs`, `publish_rows`), for the
verdicts (`FilterVerdicts`) and again for the plain ways (`FilterWays`). The table has a place for
each publisher, querier and matching listener the build bounds (`FILTER_ROWS`, 100 + 16 + 16 = 132 at
the defaults, `deploy/Kconfig.limits`), so a walk is 264 stores whatever stands: the disassembly of the
shipped library's `publish_verdicts` ends its loop at a compare with `0x210`, 132 words of four bytes.
The bench holds one publisher at most; a walk costs the bound and not the rows.

zenoh-pico keeps each filter's state in the filter (`vendor/zenoh-pico/src/net/filtering.c` @
`static void _z_write_filter_ctx_update_state(_z_write_filter_ctx_t *ctx) {`) and walks the filters
the session holds, a list of the ones declared, when a local entity comes or goes
(`vendor/zenoh-pico/src/net/filtering.c` @
`for (_z_write_filter_registration_t *registration = session->_write_filters; registration != NULL;`):
its cost is the filters that exist, never a bound.

## 3. The target structure

A walk costs the rows that stand. The words keep the meaning they have (each place holds its row's word,
or `0`), and a put still reads one word with nothing taken. What changes is how a walk reaches the
places it must clear: it keeps the set of places it left a word other than `0` at (a bit a place,
`FILTER_ROWS` / 32 words), writes the words of the rows that stand, and clears only the places the
last walk wrote that no row stands at now. A place no walk wrote holds `0` from the table's making, so
the words after a walk are what the full pass wrote. The set is written and read under the session's
lock alone, by the walk; its words are atomics only so that the structure the puts read with nothing
taken stays `Sync`.

This is the cost model zenoh-pico has (a walk is the filters that exist) without its structure (a
filter's state written by each event that moves it, under the filter's own mutex): wz keeps the one
writer of every word, the hold that lets the lock go, which is what lets a put read its way with
nothing taken.

## 4. Steps

Each step is one commit, measured against `a65c97f3d8` with the same command, and taken back if the
operations it names do not go down.

1. **The walk writes the rows that stand** (`filter_verdicts.rs`: `publish_rows` and the written
   places of `FilterVerdicts` and `FilterWays`). Expected from section 1: about 1,750 of the 1,900 of a
   walk, so declare-pub down by about 8,700, declare-sub and declare-qbl by about 5,200, open by the
   walks it runs. Measure: `scripts/pico-compare.sh opprofile` with ops
   `declare-pub,declare-sub,declare-qbl,open`, on this lane's tip and on `a65c97f3d8`.
2. **Read again after step 1**, from its run: declare-sub and declare-qbl (1.16 and 1.21 less the walk:
   the entity's row, its key's declaration and the two sends of `announce`, against
   `_z_declare_subscriber`), and get (1.33: the reply's read and the stages
   `scripts/host-bench/op_stages.tsv` leaves unclassified on W). Each is designed here before it is
   written, from the call tree of that run.

## 5. What another lane holds

The lane that sends a bare put with nothing of the session held adds a prepared put a place to the same
walk (`PreparedPuts::forget_all` over `FILTER_ROWS` slots). When the two meet, its forgetting reads the
same written places, so it too costs the rows that stand.

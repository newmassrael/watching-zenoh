# The Windows size verdict read from one run's compiler

Status: decided and built, 2026-12-24 (section 8). The rule is D9's, in `docs/upstream-parity.md`
rules 4, 7 and 11; this note is the reason for it. No Windows run of it has been read yet.

## 1. The question the comparison answers

The Windows lane asks which of two libraries built by the same compiler is the smaller. It does not
ask how many bytes one compiler build makes. D9 rule 1 already says so: the ratio is held, and both
libraries are built on one host in one run, so what the host moves alike on both sides cancels. The
exact compiler version came in with rule 4 (the rows hold to the lane's declared toolchain) and rule
11 (a lock is held by the compiler that judges it), because the reading of today is compared with a
number read on another day.

The hosted runner moves its compiler on its own. It now states 19.52.37032, the pin names
19.52.37029, and the lane has no verdict at all until 210 rows are read again. The current public
channel lists only the new one.

## 2. What a run does today

Read in `scripts/host-bench/windows/size_ceiling.ps1`, `scripts/lib/pico_windows_package.py` and
`scripts/lib/pico_host_ceiling.py`:

- **The run builds both sides.** The package step has built wz's library, and the script builds
  zenoh-pico to the end. Only then does it ask `cl` for its banner, and a version other than the
  pin's ends it before `reading.json` is written. So the run is refused with both libraries built
  and neither compared.
- **The package is already built by the moved compiler.** `--pinned-toolchain`, which the package
  step asks, holds the toolset's name (14.52.37025) and CMake. Both compiler builds are installed
  under that one name, so the package step passes with either.
- **wz's side does not state its compiler.** The reading states zenoh-pico's banner. The package's
  input record states the toolset's name, which does not tell the two builds apart
  (`c_compiler_identity`). That both sides had one compiler follows from one job on one machine and
  is not checked.
- **The table.** 222 Windows rows: 210 read at 19.52.37029 (66 doors locked at their budget, 80 doors
  still a ratchet, 62 rows that only refuse growth, 2 rows held to WIN) and 12 unfilled. The two rows
  held to WIN read 1.5808 (x64) and 1.9284 (x86).

## 3. What each verdict needs

| question | both numbers from this run? | needs a number of another day? |
|---|---|---|
| WIN: is wz's text under zenoh-pico's | yes | no |
| a door within its budget: text with it less text without it | yes | no, the budget is the owner's number |
| growth: has wz's text grown since it was recorded | no | yes: 144 rows (80 + 62 + 2) are held by this alone |

The first two stand under any compiler with no change of what they mean. The third is where the
choice is. If the rows become a record that is only looked at, those 144 rows refuse nothing: the two
WIN rows read a known LOSS, which cannot be the gate, and the others have no win target.

## 4. The proposal

1. **One compiler per run, stated by both sides.** The run finds its compiler once, before it builds
   anything, and hands it to both builds. Each side's record states the banner. The judge refuses a
   reading whose two sides state different banners, or one side that states none.
2. **The verdict is this run's.** WIN and the budgets are judged from the texts of this run, whatever
   the version. No row is needed for them.
3. **A row is a record with its compiler beside it.** A case holds one reading per compiler version,
   and each reading names the commit of wz it measured. A new version adds a reading and moves none.
4. **Growth is compared within one compiler.** Where the case has a reading of this run's version,
   this run is compared with it, with the tolerance as today. Where it has none, the run also builds
   the recorded commit with this run's compiler and compares with that. That build is the new
   version's reading, and the run prints it to commit. Until it is committed each run builds it
   again: a missing reading costs time and is not a failure.

### How a compiler's move is not read as growth

With R the recorded commit, T the tip, and the old and new compilers:

- the compiler's part is R by the new compiler less R by the old one, printed and judged by nothing;
- the code's part is T by the new compiler less R by the new compiler, the only part that is judged.

A comparison of T by the new compiler with R by the old one holds both parts in one number. It is
never made, in either direction: a compiler that makes the library smaller would hide a growth.

### What stays refused

- Two sides of one run with different compilers, or a side that states none.
- Two sides with different linkers, CMake builds other than the pinned one, unwind data on one side
  only: as today.
- A case with no reading of any version (rule 7): it has no recorded commit to build.
- A locked WIN that reads LOSS under the new compiler. The answer to the question changed, and it is
  reported as that.

### A door over its budget only because the compiler moved

The recorded commit built in the same run tells it: R is over the budget too. The run then reports
both numbers and does not fail, and the budget goes to the owner, who approved it in bytes. A door
where R is within the budget and T is not fails as today.

## 5. The text of D9 that changes

| rule | today | proposed |
|---|---|---|
| 4 | "so a lane that declares its toolchain [...] holds its rows to that toolchain in `--check`, refuses a reading of another, and a move of the pin reads the rows again in the change that moves it" | a reading is compared only with a reading of its own compiler; a run of a version the case has no reading of builds the recorded commit too and compares with that |
| 7 | "A row whose `ratio_at_most` is null fails `--check` with the row this run reads" | kept for a case with no reading of any version; a missing reading of one version is not an unfilled row |
| 11 | "A locked row graded by a reading of another compiler fails, naming both, and prints the row that reading sets" | on the Windows lane a lock is judged from this run's two sides, so no compiler of another day is asked; its reading of a new version is printed to commit |

Rules 1, 2, 3, 5, 6 and 10 keep their text. "The ratchet only moves down" keeps its meaning: it is
read within one compiler. The Linux rows are not touched: their compiler is the one the tree builds
(`docs/design/pinned-host-cc.md`).

In the code, `MSVC_COMPILER`, `off_pin_findings` and the compiler half of `reading_pin_findings` go,
with the script's refusal after the build. `moved_compiler` stays for Linux. The table's schema moves
from one `reading` to readings by version, and `--view` with it, which a consumer reads.

## 6. What is not known

- **The recorded commit of the 210 readings.** A row states a date and, in 4 of 222, a landing; no
  row states the commit it measured. The first run under this rule has to choose one commit. Until
  it is chosen, the growth between that reading and today is not told apart.
- **What the compiler moves.** No reading by 19.52.37032 exists. Rule 4 records 2.1 percent on
  zenoh-pico from 19.44 to 19.52; nothing is recorded between two builds of 19.52.
- **The time.** A run that lacks a version's readings builds the libraries of its width twice. The
  time of that step on the hosted runner was not read. The library cache holds them by source and
  compiler, on a machine that keeps it.
- **The toolset's own name.** `MSVC_TOOLSET` is pinned to one directory. When the runner moves that
  too, `--pinned-toolchain` refuses the package build itself. The same rule could serve it, but it
  is a promise about the package that ships, so it is a decision of its own.

## 7. The questions

1. Growth: the recorded commit built again in the run (section 4), or rows that are only looked at,
   with growth on Windows refused by nothing.
2. A door over its budget only by the compiler: reported to the owner (section 4), or a failure.
3. Which commit the first readings of the new version are taken from.

## 8. What was decided, and how it is built

Decided by the coordinator under the owner's delegation, 2026-12-24:

1. Growth is compared with the recorded commit built in the same run. The code's part is judged and
   the compiler's is written down.
2. A door over its budget only by the compiler is reported. A case held to WIN can still fail, since
   the two sides of one compiler are what it is judged by.
3. The first readings of a new version are of commits that stand on `main`, and from here each
   reading states its commit and the compiler of both sides.

What differs from the proposal:

- **The commits of the rows, which stated none, are the ones the readings were made at**, and
  not the landings that wrote the rows. The commits that wrote them name a run or a commit: d15c50cbd2
  (76 rows), f1692ff68a (74), 07d70d2cd9 (4), the Platform runs 47994178989 at 88c2ab6ef5 (52) and
  48194602401 at bdb818ed19 (2). All five stand on `main`.
- **A recorded commit builds its own reference too.** Its build asks zenoh-pico for other switches
  than today's (`BATCH_UNICAST_SIZE`, and `Z_FEATURE_RX_CACHE` at f1692ff68a), so this run's
  reference is no same build of its libraries.
- **It is read by its own size lane** (`scripts/lib/pico_windows_recorded.py`), from the libraries its
  rows need alone: 84 of the 110 its lane builds at d15c50cbd2, 80 at f1692ff68a. It is given this
  run's Kconfig interpreter, since 88c2ab6ef5 looks for one only in its own checkout, and builds
  with the Rust toolchain it pins (1.97.0 at 88c2ab6ef5 and bdb818ed19).

### In jobs of their own

One job did not hold the double build. In Platform run 48194602401 (2026-12-09) the package job of x64
took 99 minutes for 92 libraries, 65 seconds each, and that of x86 had run 108 minutes, 70 seconds
each, when the job's 120 minutes cut it: the like-for-like rows of x86 had no verdict from that day
on. A width has 117 libraries now, and a first run by a new compiler needs 117 (x64) and 116 (x86)
of recorded commits beside them. So the Platform workflow reads them in three jobs beside the package's:

- `pico-size-libraries`, each width in three parts of 39 libraries, 46 minutes at 70 seconds each. A
  part builds its own zenoh-pico and leaves the texts of its libraries.
- `pico-size-recorded`, each width in four parts of 29 or 30 libraries, 35 minutes, and for each
  recorded commit of the part its checkout and its own zenoh-pico. It first reads which rows have no reading by this
  run's compiler, and builds nothing where each has one.
- `pico-size-join`, which builds nothing: it grades every row from the texts.

Every library is in one part. The packager's selftest holds the workflow's list of parts to all the
libraries and to fifty each, and the join refuses parts that leave one out, hold one twice, or differ
in commit, compiler, linker or zenoh-pico. A part with nothing to build is refused, except where the
recorded commits ask for fewer libraries than there are parts: the parts past the last library say so
and end, and the join still holds the others to the whole list. How many builds run at once is read
from the machine's cores (`build_width`).

One case is left. The parts are different runners, and while the hosted image is being replaced two of
them can hold two builds of the compiler. The join refuses that, naming the compiler as what
differs, and the run is asked again.

The run prints the seconds each recorded commit took; the first run's are to be written here.

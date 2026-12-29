# Tool memory budgets

Status: reference, 2026-12-22.

Every python tool of `scripts/lib` has a memory budget, written once in
`scripts/lib/tool_budgets.toml`, held by the tool itself while it runs, and measured
on the tool's representative input by a gate. A tool that starts to grow with its input
is stopped by its own budget before it can take the machine, and a change that makes it
grow is refused by the gate before it lands. `scripts/lib/tool_memory.py` is the one
module that reads the table and holds a process to it, imported by every tool;
`scripts/lib/tool_memory_gate.py` measures a run and is the gate. They are two, so that a tool
that holds itself is not read as reading what the gate reads.

## What happened

On 2026-12-10, on a 31 GB workstation, one python process of a session held 13.4 GB of
anonymous memory and 14 GB of swap (28.4 GB of address space) when the kernel's global
OOM killer stopped it, and the session's scope with it; half an hour before, the same
scope had reached 19.8 GB of memory and 17.1 GB of swap. At the kill, eighteen python
processes of consecutive pids each held 1.0 to 1.6 GB, nearly all of it in swap: the
shape of `lane_digest`'s forked workers, which each start from the parent's caches.
The parent forked them when it held about 1.2 GB and grew afterwards. Nothing in the tree
said how much a tool may hold, and nothing measured it, so the growth was found by the
kernel.

## The causes, as classes

A python tool grows with its input when it keeps what it has read:

1. **Unbounded caches keyed by content.** `functools.lru_cache(maxsize=None)` over a
   whole text (a parse, an AST, an unparsed reach) and module dicts keyed by commit keep
   every text and every derived structure for the life of the process. A process that
   reads two trees keeps both; one that reads a range keeps all of it. An AST costs tens
   of times its source.
2. **Forking after the caches are built.** A worker forked from a 1.2 GB parent shares its
   pages until either writes them. CPython's reference counts write a page whenever an
   object on it is touched, so every worker comes to hold its own copy of what it reads,
   and a pool of one worker per core multiplies the parent by the core count.
3. **A whole output as one string.** `subprocess.run(..., capture_output=True)` of a
   listing whose length is the input's (`nm`, `objdump -d`, `git log`, `git cat-file
   --batch`), then `splitlines()`, holds the output twice before the first line is read.
4. **Every record of a run in one structure,** kept to the end when each could be
   written as it is made.

## The structure

### Streaming first

A tool reads its input as a stream: lines of a pipe (`Popen(...).stdout` iterated), a
generator over records, the columns it needs kept and the rest dropped as each record
goes by, results written as they are made. A cache is bounded (`lru_cache(maxsize=N)`)
or scoped to the unit of work (the commit, the file) and dropped with it. A pool sizes
itself by memory as well as by cores: `tool_memory.room_mb()` is what the tool may
still take.

### The table

`scripts/lib/tool_budgets.toml` is the single source. Each run of a tool is a table:

```toml
[tool."dll_lanes.py --check"]
mem_mb = 6144
where = "bx"
```

`[tool."<script> <flag>"]` is a run with that flag; `[tool."<script>"]` is the tool's
budget for any run whose flag has no table. `mem_mb` is the most MB the run may hold,
counted as the proportional anonymous memory and swap (`Pss_Anon` + `SwapPss`) of the
tool's process and every process it forks, so a page shared by N processes counts once.
`where` is `local` or `bx`: the session guard reads the table and refuses a `bx` run on a
session's own machine (`bx -- python3 scripts/lib/<tool> <flag>` is the way to run it).
The form is fixed (sorted tables, two keys in order, one blank line between) and read
without `tomllib`, which the floor interpreter (3.10) lacks; the selftest reads the
tree's table with `tomllib` too where the interpreter has it, and requires the same.

### Held while it runs

A tool's `__main__` block calls `tool_memory.hold(__file__)` first. `hold` picks the
run's table, and holds the tool to its `mem_mb`, or to 15/16 of the line its cgroup ends it
at where that is less (`memory.max` of each level, less what others there hold). A bx grant
(`BX_GRANT_MEM_MB`) is what bx planned the run with and no line (bx RFC 0007):

* **Its own process and its forks.** What the tool holds is summed as `mem_mb` counts it (the
  table, above). A program it runs (git, cmake,
  cargo) is not counted: what a build holds is its compilers' and its job count's, and a
  budget that counted it stopped `fixtures.py` at 517 of 512 MB in the middle of a CMake
  build that did nothing wrong. A tool a tool runs holds itself. What bounds a run whole,
  its programs with it, is its cgroup.
* **Read by another process.** A watcher, forked by `hold` before the tool does anything and
  no child of it, reads the tool and its forks every 50 ms. A first version read in the tool,
  by an interval timer: its signal cut what the tool was in, an `unlink` or a directory copy
  that Python does not retry after EINTR, and a sum longer than the timer's turn recursed.
  A thread would make every fork of the tool a fork of a threaded process.
* **Ended, not swapped.** Past its limit the watcher says so on stderr and signals the tool,
  where `OverBudget`, a `SystemExit` of status 75, is raised once: no `except Exception`
  catches it, its finally blocks run (`subprocess.run` ends its program), uncut, and it
  ends. A process that catches it and grows by a quarter of its limit after it was told is
  killed, with every process it started: how far past its limit it stood when it was told,
  and how soon it ends, are the machine's and not its own.
* **Stopped with what it runs.** At the first read past its limit a tool's processes (a pool's
  workers, the programs it waits on) are killed as the stop is raised in it (first, or the end of the worker it waits on lets it
  end 0 before it was told): a pool left
  running while the tool's finally blocks join it went on growing (15 workers took a 16 GB
  grant to its ceiling on 12-10). A tool that catches the stop still ends 75.
* **Nothing left behind.** A fork of a held tool asks the kernel for SIGKILL when the process
  that forked it ends (`PR_SET_PDEATHSIG`), and ends at once if that process is already gone:
  a worker of a killed pool no longer runs on under init (63 of them held 29 GB on 12-10). A
  tool ended by SIGTERM tells what it runs to end and runs its finally blocks.
* **The machine's share.** A budget bounds one run; a caller that starts a tool once per
  commit and lane starts dozens at once (65 runs of `commit_verdict`, 30 GB, on 12-10). So a
  tool outside bx reserves its MB, before it runs, in a ledger every held tool of the machine
  reads under a lock (`$XDG_RUNTIME_DIR/wz-tool-memory-<uid>/ledger`), and waits, saying so,
  while the reservations would pass half the machine's memory. A reservation of a process
  that has ended (its pid and start time no longer a live process's) holds nothing. A tool
  another held tool runs is inside that one's reservation and tree; a bx run is inside its
  grant, which bx admitted.
* **Not held in an action of bx.** bx keys an action's product by the files its run reads, so a
  budget read there is an input: one table of every tool's budget made each tool's products, and
  all that is made after them, again for the row of any (22 of 1,200 landings moved the table and
  remade 408 products between them). A budget changes no byte of a product, so `hold` returns
  before it looks at the table where bx names an action (`BX_ACTION`), and
  `derive_outputs_gate.py` refuses an action whose inputs cover it. What bounds such a run is the
  `memory` its action declares, or what bx learned of its runs. The tool is held as before wherever
  else it runs: its selftest, its check, a session's own machine.
* **Not held where it cannot be.** On a platform with no /proc (Windows, macOS) `hold` reads the budget and does not hold it.
* **Pools.** `pool_size(most, per_mb)` is how many workers of a size the limit has room
  for beside what the tool and its forks hold now.

Why not `RLIMIT_AS` or `RLIMIT_DATA`: a limit is inherited by every program the tool
runs, so a cargo build under a gate would be held to the gate's budget, and `RLIMIT_AS`
counts address space, which a python process reserves far beyond what it holds. Why not
a cgroup per tool: a process cannot make one without a delegated hierarchy, which hosted
runners and build hosts do not give, and a cgroup holds the programs the tool runs too.

### Measured on its representative input

`tool_memory_gate.py --check` is red where

* a tool of `scripts/lib` (a file with a `__main__` block) has no `[tool."<script>"]`,
  or its `__main__` does not call `tool_memory.hold(__file__)`;
* a tool with a `--selftest` has no `[tool."<script> --selftest"]`;
* a table names no tool, or a flag its tool does not name, or is out of the form;
* a `--selftest` run of a tool the change touches (of every tool when the table changes; with
  `--all`, of every tool whose selftest is no leg of Layer C0) held more than its table allows,
  or failed where no other lane runs it to say so. A selftest that is a leg of the lane holds itself to its table there, and a run past
  it ends that leg, so the lane does not run it twice.

The first three are asked with no selftest run of what a landing changes (`--range`, by
`land_preflight.py`) and of what a commit stages (`--staged`, Check 19 of the commit hook), so a
tool with no row is refused before anything is built on it.

A run is measured in a child that writes its own peak (`VmHWM`) at exit; the group is read
from /proc while it runs and judged as `hold` judges it, its largest processes named, and a cap stops the whole group, so a measurement cannot take
a machine down the way the tool it measures did. A selftest takes seconds, so the check
is a gate a push can run; `--all` is the lane's.

`tool_memory_gate.py --census` measures every `--selftest` and `--check` of `scripts/lib` and
`scripts/host-bench` one after another, a line each as it ends; it is how the budgets
were first set, and runs through bx.

## lane_digest

`lane_digest` analyses a whole tree, and the runs of its callers (`lane_verdicts`, `red_lanes`,
`commit_verdict`, ...) that analyse trees through it are budgeted as it is; a mode of a caller
that analyses no tree is budgeted by its own measurement (`red_lanes.py --check` and
`commit_verdict.py --check` read tables and workflows, some 40 MB, and run anywhere), and a
budget of the first kind run where the second is meant holds back every tool beside it on the
machine's share, which serialised Layer C0 on a hosted runner. Its pool of forked workers was sized by cores and by the
machine's free memory, not by what the tool may hold; it is now also sized by the room its
budget leaves (`tool_memory.pool_size`, `_WORKER_MB` a worker, which `wz_jobs.WORKER_MB`
holds), and the parent freezes what it made before the fork (`gc.freeze`), so the workers'
collections do not copy the parent's pages. What remains is the parent's own growth across
commits: its caches by commit and by text are unbounded, and a run over many commits holds
every one; bounding them by commit is the next step, each one a pure function of its full key
(commit or blob) so that an evicted entry is made again the same.

### Where a tool holds it

`tool_memory_gate.py --measure --sites N -- SCRIPT ARGS` runs the tool with its allocations traced
and writes the N source lines that hold most of them, when it ends or when the measurement's cap
stops it (it is asked with SIGUSR1 and given time to write them first). A tool past its budget is
fixed at those lines, not given more.

## How a budget is set

A `--selftest` budget is its measured peak with room for the interpreter's variance; a
run's budget on real input (`[tool."<script>"]`, `--check`) is its census peak with room
for the tree to grow. A budget is raised only in a change that says why the tool holds
more, measured; a tool that holds more because it reads more is restructured to stream
instead.

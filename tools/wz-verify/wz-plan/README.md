# wz-plan

The lane planner of RFC 0001 (`docs/rfc/0001`), ported from Python to Rust. Given the same tree
and base, it prints the same plan and computes the same digests as
`scripts/lib/gate_ledger.py` and `scripts/lib/lane_digest.py`. It changes neither which lanes
are selected nor how a digest is defined. Whether `scripts/run-ci.sh` should stay an input of
every lane is a later owner decision, not this port's.

The parity target is the Python on `origin/main` together with its commit "Leave a module's
inert tables to the code that reads them" (Change-Id I49a76b77). That commit adds three rules,
and all three are ported:

- A module's inert top-level tables are inputs only for code that reads them.
- A function name containing `:`, `.` or `-` is followed.
- A computed call (`eval`, `compgen`, `declare -f`/`-F`, or an expansion glued to the start of a
  function name) puts the lane on the whole of `run-ci.sh`.

## Entry points

`scripts/verify-once.sh` calls `python3 -I scripts/lib/gate_ledger.py <cmd> ...`. The binary
takes the same subcommands and options:

| Python | Rust |
|---|---|
| `gate_ledger.py plan [--mode M] [--base B] [--head H] [--reason R] [--tier T] [--ids-out F]` | `wz-plan plan ...` |
| `gate_ledger.py units [--head H] --ids I` | `wz-plan units ...` |
| `gate_ledger.py record --mode M [--head H] --results F --ids I [--reason R] [--started T] [--log L]` | `wz-plan record ...` |
| `gate_ledger.py summary [--base B] [--head H]` | `wz-plan summary ...` |
| `lane_digest.py [--root R] [--rev] [--base] [--head] --check\|--lanes\|--digest ID\|--record ID\|--explain ID\|--select` | `wz-plan lane-digest ...` |

`wz-plan [--root DIR] parity [-- ARGS...]` runs `lane_digest.py ARGS` and `wz-plan lane-digest
ARGS` on the same tree and compares their stdout and exit codes (`src/parity.rs`). Without ARGS it
compares `--lanes` and `--digests`: every unit of HEAD and its digest, the contract above. The
run over this repository is `cargo test --release -p wz-plan --test parity -- --ignored`.

`wz-plan [--root DIR]` names the checkout. The default is the top level of the checkout the
command runs in.

Exit codes match the Python:

| Case | Exit |
|---|---|
| `plan` with lanes to run | 1 |
| `plan` with no lanes to run | 0 |
| `--all` refused | 3 |
| Unreadable tree or store (`gate-ledger: ...`, `lane_digest: ...`) | 2 |
| Rejected command line | 2 |
| An error the Python would end with a traceback | 1 |

## Profile of `--plan`

The brief asked for a cProfile run of `--plan`. The guard (rule C4) refused it, because it
executes a gate under `scripts/lib`. **No profile was measured.** What follows comes from reading
the code. It is a cost model, not a measurement:

- **Blob reads.** `git_tree.py` starts a `git cat-file` process for each blob it reads. This
  port reads every blob of a tree through one `git cat-file --batch` process.
- **Digests.** A `changed` plan computes D(L, t) for every lane of G(head) at the head. It then
  computes it again at the merge base, reading the base with the head's declaration. Each digest
  needs an analysis. An analysis follows the lane's `run-ci.sh` definitions, every script and
  module those name, the workspace closure of each cargo call, and the lock projection. Both
  implementations cache these per tree and per lane entry.
- **Explanations.** `print_plan` calls `explain` for every `run` row. With 192 rows that is
  192 calls. Each call records the lane at the head and again at `plan.base`. `plan.base` is
  the base **ref** (`origin/main`), not the merge base. Whenever the two differ, the ref is a
  third tree, and every lane is analysed there as well.
- **Parted lanes.** `lanes()` runs the planner. The planner runs the listers of the parted lanes
  in a checkout of the tree. When HEAD is not that tree, or tracked files are modified, that
  checkout is a whole `git archive` unpacked into a temporary directory.
- **Shared code in run-ci.sh.** Every lane's key holds `run_layer` and the code of
  `run-ci.sh` outside its functions. An edit there therefore moves every lane. This is part of
  the digest's definition, and the port keeps it.

## Structure

The modules mirror the Python files, so a reviewer can read them side by side. Those marked
(wz-corpus) are shared with the gates and live in the `wz-corpus` crate of this workspace:

| Module | Python | What |
|---|---|---|
| `Corpus::commit` (wz-corpus) | `git_tree.py` | a commit's path table and blobs |
| `lane_decl` | `lane_decl.py` | `scripts/lib/lanes.toml` |
| `lane_graph` | `lane_graph.py` | Cargo workspaces, closures, lock projection |
| `runci_plan` | `runci_plan.py` | the dispatch table, the units, the hosted runs |
| `lane_units` | `lane_units.py` | `lane_units.toml`: what a lane asks, its parts, the armings' oracles |
| `yaml` (wz-corpus) | PyYAML `safe_load` | the hosted workflows |
| `shell` (wz-corpus), `calls` | `lane_digest.py` | the shell reader and the cargo calls |
| `pytok`, `pyparse`, `ast` (wz-corpus) | CPython `ast` | a Python 3.12 parser, enough for `ast.walk` |
| `pyrefs` | `lane_digest.py` | what a Python script imports, spawns and names |
| `pyre`, `py` (wz-corpus) | `re`, `json`, `str`, `os.path` | Python's semantics where an output depends on them |
| `digest` | `lane_digest.py` | G(t), D(L, t), `explain`, `select`, `check` |
| `ledger` | `gate_ledger.py` | the receipt store and the plans |

Python's module-level caches (contexts, analyses, machine readings) are fields of one
`Digester` per process.

## Parity method

- The selftests of `lane_digest.py` and `gate_ledger.py` are ported as tests over the same
  fixtures, with the same assertions. Their names start with `digest_` and `ledger_`. The
  helper modules' tests carry the prefixes `py_`, `pyre_`, `git_tree_`, `lane_decl_`,
  `lane_graph_`, `yaml_`, `shell_`, `calls_`, `pyrefs_`, `pytok_`, `pyparse_` and `runci_plan_`;
  those of `py_`, `pyre_`, `git_tree_`, `yaml_`, `shell_`, `pytok_` and `pyparse_` are tests of
  `-p wz-corpus`.
- `pyparse_matches_cpython_on_the_tracked_python` parses every tracked `.py` file and a set of
  edge snippets. It compares the parse with CPython 3.12's `ast`: node kinds, the order of
  `ast.walk`, line numbers and constants.
- End to end, run both planners on the same tree and diff their outputs:
  - `plan --mode changed` stdout;
  - `lane-digest --lanes` and `--digest` for every lane;
  - `units`.

## Where the Python is ambiguous or wrong (kept, listed)

1. `print_plan` explains a `run` row against `plan.base`, the base ref. Selection compares
   against the merge base. An explanation can therefore disagree with the selection, for example
   "not selected" on a row that runs.
2. An exception the Python does not catch ends in a traceback with exit 1. Here it is one line,
   `wz-plan: uncaught <kind>: <text>`, also exit 1.
3. A command line argparse rejects prints a different usage text. The exit code is still 2.
   Unique option prefixes are accepted, as argparse accepts them.
4. `--selftest` (both modules) is replaced by the cargo tests. It exits 2 with a pointer to
   them.
5. `lane-digest --digest ''` and the other empty IDs are falsy in Python, so the command falls
   through to `select` with base `None`. Here it reads the ref `"None"`, as Python does.
6. **Output order.**
   - Python's stdout is block-buffered under a pipe. A refusal written to stderr can then appear
     before the plan in a merged stream.
   - Here each line is written as it is produced.
   - The bytes on stdout are the same.
7. **The default root.**
   - The Python modules use the checkout that contains the script.
   - This binary uses the top level of the checkout it runs in.
   - `--root` makes the choice explicit.
8. **Receipts and results files are read with serde_json.**
   - `NaN` and `Infinity` are refused, where Python accepts them. A receipt holding one is
     ignored.
   - UTF-16 and UTF-32 are not detected.
   - An integer outside the i64 range is read as text.
   - A float exit is "unmeasured" in both.
9. YAML errors carry yaml-rust2's message, not PyYAML's. Either way the plan is refused with
   exit 2.
10. `lane_decl` finding texts that only the Python's `--check` prints are not reproduced word
    for word.
11. **Python features with no exact port.**
    - `\N{...}` escapes:
      - only a character's own name is resolved; aliases are refused;
      - the name table is Unicode 17, where Python 3.12 uses Unicode 15.
    - Identifiers are not NFKC-normalised.
    - The parser accepts some text CPython would reject. That text is not in the tree.
    - `\w` and `str.isalnum` follow the Unicode tables of the regex crate.
12. A path that is not UTF-8 is decoded with replacement characters.
13. `git archive | tar -x` replaces Python's `tarfile` for the parted listers' checkout.
14. **Programs the digest asks about the machine** (`rustc`, `cargo`, `cc`, `python3`):
    - they run with stdin closed, where Python inherits it;
    - a program that is missing is written as Python names the error, for example
      `unavailable: FileNotFoundError`.
15. The planner's tables (what each lane asks, the parted listers, the armings' oracles) are one file,
    `lane_units.toml` here, which `scripts/lib/lane_units.py` reads too. It is built into this binary,
    so a planner reads the table of the checkout it was built from.
16. JSON values have no float type. The planner never writes a float.

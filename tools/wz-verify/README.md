# wz-verify

The static gates of watching-zenoh that read the Rust corpus, in Rust, over one reader of that
corpus. A standalone cargo workspace (its own `[workspace]` and `Cargo.lock`, like `xtask/`):
the `crates/` workspace never builds it, and it builds nothing of `crates/`. It reads the tree
as text and as syntax.

## Why

Measured 2026-12-04 (cProfile): 29 Python gates under `scripts/lib` each re-lex the ~2,900
`crates/**/*.rs` files to strip comments (`rust_comments.strip_comments`). `limit_read_gate.py`
took 270 s, 191 s of it stripping; `policy_read_gate.py` 186 s, 92 s stripping. The cost is
the same work done once per gate, and by a scanner that decides by shape what the language's
lexer decides by definition.

## Structure

```
tools/wz-verify/
  Cargo.toml            the workspace: wz-corpus, wz-home-path, wz-round-prose, wz-verify, wz-plan
  wz-corpus/            the one reader of a tree and of its corpus (a library)
    tree.rs             Corpus, SourceFile: enumeration through git (a work tree or a commit),
                        lazy per-file views (text, TOML, JSON), cargo metadata once per question
    git.rs              git as git_tree.py runs it; one cat-file --batch per commit
    scratch.rs          temporary directories and fixture repositories
    py.rs, pyre.rs      Python's str, os.path, json.dumps, textwrap.wrap and re, where an output
                        depends on them
    argparse.rs         CPython 3.12's argparse over a table a port declares: parse, help, errors
    pytok.rs, pyparse.rs, ast.rs   a Python 3.12 parser
    yaml.rs, shell.rs   PyYAML's safe_load; the shell reader of lane_digest
    xml.rs              xml.etree.ElementTree over expat: the tree, or ParseError's text
    text.rs             lookbehind, fnmatch and repr as the Python gates use them
    gate_report.rs      what a gate prints, and its exit code
    strip.rs            comments (and literal bodies) blanked, by ra_ap_rustc_lexer
    syntax.rs           items, structs, test-only spans, module declarations, by syn
    tables.rs           top-level const and static items, the strings they hold, and the names
                        and calls of the code that reads them, by syn
    cfg.rs              cfg predicates, derived Default, #[path]
    modules.rs          the files only a test build compiles (module resolution)
    lines.rs            byte offset -> line
  wz-verify/            the gates and their command line (a binary)
    build.rs            the registry: one module per file of src/gates/, and ALL
    gate.rs             the Gate trait, the argparse of a standard
                        gate, Context (one corpus per process), Site
    gates/<module>.rs   the port of scripts/lib/<module>.py, one file per gate (PORTING.md)
    decl.rs             the [[limit]] rows of deploy/wz-config.toml the gate reads
  wz-home-path/         the rule of home_path_range_gate, and the binary the push hook runs it
                        as: no dependency, so no change of a gate builds it again
  wz-round-prose/       what a round's prose is held to before the ledger freezes it: the rules of the
                        three gates that read one, and the binary a landing's filing runs them as.
                        It uses wz-corpus alone, so no change of another gate builds it again
  wz-plan/              the lane planner of RFC 0001 (its own README)
```

**wz-corpus.** A `Corpus` is the files git says a tree has, the content a commit of it carries:
for a work tree, the tracked files, a staged addition included, with their working-tree content
(`git ls-files --stage`, minus `--deleted`; a file git does not track is no part of it); for a
commit, the blobs of its tree (`git ls-tree -r`, contents through one `git cat-file --batch`). Its `entries` are git's listing (a submodule's
gitlink too) in git's order, the path table the planner reads; its `files` are the blobs in path
order. `toml` and `json` read a file once, keys in the file's order as `tomllib` and `json` keep
them; `cargo_metadata(dir, args)` and `cargo_tree(dir, args)` run one cargo per subcommand,
directory and argument list.
The git blob id is each file's content digest (`SourceFile::blob_id`). Each view of a file is computed on first use and at most once per
process (`OnceLock`): its text, the text stripped with literals kept or blanked, its line index,
its syntax; `Corpus::test_only_files` once per directory. `Corpus::par_map` spreads a gate's
per-file work over the cores.

Every offset is a byte offset into the file. The stripped text keeps the file's length (a
blanked byte becomes a space, a line break stays), so a match found in it, a span the grammar
gives and a line number all name the same place.

**wz-verify.** A gate is the file `src/gates/<module>.rs`, named by the Python module it ports,
exposing `pub const GATE: &dyn Gate`; `build.rs` declares every such file and lists it in
`gates::ALL`, so a port adds one file and edits no list. `Gate::python` is the script's path;
`Gate::main` takes the script's own argv and returns what it prints and its exit code (0 pass,
1 fail, 2 usage, and any other the script gives). Its default reads the argv with the table
`Gate::cli` gives (`wz_corpus::argparse`, CPython 3.12's argparse over a declared table) and runs
`--selftest`, `--list` or `--check`, with the script's name as the program name.

```
wz-verify [--root DIR] <module> [ARGS...]   one gate, as the script runs
wz-verify [--root DIR] run <module>...      several gates (with Gate::check_args) over one corpus
wz-verify [--root DIR] trace <module> [ARGS...]  one gate, then what its run read
wz-verify list                              every gate, its script and what it declares it reads
bash scripts/wz-verify.sh <module> [ARGS...]  a wired gate, as hooks and lanes run it (builds first)
```

`--root DIR` names the tree; by default it is the git top level of the current directory.

No verdict cache: RFC 0001 already keys a lane's verdict by the digest of what it read
(`docs/rfc/0001-*.md` section 4), so a second cache here would be a second key for one
question. What this tool saves comes from one process lexing and parsing each file once.

## How the binary is built

A submission, a derive of a landing and the hook that judges it each wait for the binary of a key nobody has
built, and any change of a gate makes a new key. So `[profile.release]` builds the crates of this workspace at a
low level, in many units and with no link-time pass, and what they stand on at a high one: a dependency moves with
the lock alone, and a build takes it from the compiler's cache. A run of a gate costs somewhat more for it, which
the build repays many times over. `[profile.hold]`, in which each gate is run over the whole repository
(Layer C0wv), keeps the high level: there the run is the time.

`wz-round-prose` is a binary apart for the same wait: the filing of a round asks it and nothing else, and it is
keyed by its own crate, the reader and the manifests.

## Parity with the Python gates

A Python gate stays authoritative until its port is wired (PORTING.md, "Wiring a ported gate");
from then the port is the gate, the script keeps only what other modules import from it, and
`parity` leaves the gate out (`Gate::wired`). Parity is shown by running both on the same tree and
diffing the bytes. `wz-verify parity <module> [-- ARGS...]` does it for one gate: it runs
`python3 scripts/lib/<module>.py ARGS` in the root and the gate in process, compares stdout,
stderr and the exit code byte for byte, prints the first differing line of each stream, and exits
0 when all three agree, 1 otherwise. `wz-verify parity --all` does it for every registered gate
with its `check_args` (the scripts run side by side, the gates over one corpus). By hand:

```
g=zenoh_c_archive_arm
python3 scripts/lib/$g.py --check >py.out 2>py.err; echo $? >py.rc
tools/wz-verify/target/release/wz-verify $g --check >rs.out 2>rs.err; echo $? >rs.rc
cmp py.out rs.out && cmp py.err rs.err && cmp py.rc rs.rc
```

`--selftest` prints the same line when it passes. Each selftest fixture case is also a cargo
test (`cargo test --manifest-path tools/wz-verify/Cargo.toml -p wz-verify policy_read`,
`limit_read`), and the corpus reader has tests of its own (`-p wz-corpus`).

### Where the readers differ, on purpose

Each is a case the Python reader gets wrong for Rust; a byte diff that shows one of these is
the Python gate's defect, not a parity failure. On the tree of 2026-12-04 none is known to
change either gate's output; the main session's diff is what establishes that.

Stripping (`rust_comments.strip_comments`):

1. A comment is blanked in place, not removed: lines agree, columns no longer shift, and
   `a/**/b` stays two tokens.
2. `cr"..."` (a raw C string) is one literal; Python reads an ordinary string after `c` and
   honours escapes inside it.
3. A shebang line is left unlexed; `#"`/`##` before edition 2024 is a `#` and what follows,
   as rustc splits it.
4. A literal body is blanked per byte, so a non-ASCII character becomes several spaces.

Items (`policy_read_gate.item_spans`, `struct_fields`):

5. A `fn`, `const`, `static` or `type` inside a `macro_rules!` template, or in a macro body
   that is neither items nor statements, is no item here; Python's regex finds it. A macro body
   that parses (`thread_local!`, a fuzz harness's closure) is read.
6. A struct whose generics nest (`struct A<T: B<u8>>`) is read; Python's `STRUCT_RE` misses it.
7. A field under `#[cfg(test)]` does not make a struct a read of the build; a
   `#[cfg_attr(P, derive(Default))]` whose `P` does not require a test build does. Python counts
   the first and misses the second.

Test-only code (`subsystem_spawn_gate.cfg_test_spans`, `cfg_test_files`):

8. A `#[cfg(test)]` on a field, a variant, an arm or a statement covers that node; Python
   covers from the attribute to the next `{...}` or `;`, which for a field runs into the items
   after the struct.
9. `#![cfg(test)]` makes its file or inline module test-only; Python does not read inner
   attributes.
10. A `mod x;` inside a test-only inline module, or under `#[path]`, or in a crate root that
    is not `lib.rs`/`main.rs` (`src/bin/*.rs`, `tests/*.rs`, fuzz targets), is resolved as
    rustc resolves it; Python resolves it beside the declaring file's stem.
11. A `#[cfg(test)]` or `mod x;` written inside a comment or a string declares nothing here;
    Python reads `cfg_test_files` from the unstripped text.

Population and inputs:

12. The population is the content a commit carries: the tracked files, a staged addition
    included, read from the disk. Python walks the disk and skips only directories named
    `target` and `.git`. An untracked or an ignored `.rs` file under `crates/` is read by
    Python and not here.
13. `limit-read` reads only `id`, `storage` and `read` of each `[[limit]]`, with a TOML parser;
    validating the whole declaration is `wz_config.py`'s own gate.
14. A file the grammar cannot read as items, statements or an expression fails the gate with
    its line; Python reads such a file by regex.
15. `-h` prints argparse's help, word for word, for a port that states its script's table in
    `Gate::cli`; a port that has not prints the options without their help strings or the
    description. Help wraps at `COLUMNS` less 2, else 78; Python asks the terminal when
    `COLUMNS` is unset, which for a gate's piped stdout is 80 as well.

## Porting further gates

`PORTING.md` says how to port one gate (one file under `wz-verify/src/gates/`) and holds the work
list: every gate script `scripts/run-ci.sh` and `.githooks/pre-push` run, with what each reads.

## Strangler order

1. A port lands beside its Python gate, which stays authoritative and stays wired in
   `scripts/run-ci.sh` and `.githooks/pre-push`.
2. The main session runs both on the port's commit and shows byte-equal output (above), or
   attributes each difference to one of the cases listed.
3. A later, separate change wires the port by the procedure of PORTING.md ("Wiring a ported
   gate"): every call goes through `scripts/wz-verify.sh`, and the script keeps only what its
   importers use, or is deleted. `upstream_citation_anchor_gate`, `store_reason_citation_gate`,
   `policy_read_gate` and `limit_read_gate` are wired.
4. Each further gate moves the same way, one module and one parity diff at a time, onto the same
   corpus.

Until a gate is wired, the `ALLOWED` and `OWN_SNAPSHOTS` lists live in both the Python gate and the
Rust module; a change to one is a change to the other, and the parity diff is what catches a
list that moved on one side only.

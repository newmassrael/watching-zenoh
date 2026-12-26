# Porting a Python gate to wz-verify

The work list is the table at the end: every `scripts/lib/*.py` script that `scripts/run-ci.sh`
or `.githooks/pre-push` runs. A port is one file and touches no shared list; several agents can
port gates side by side and merge without a conflict.

## One gate, one file

1. Create `wz-verify/src/gates/<module>.rs`, where `<module>` is the script's Python module name
   (`scripts/lib/policy_read_gate.py` becomes `gates/policy_read_gate.rs`). `build.rs` finds
   the file, declares the module and adds it to `gates::ALL`; nothing else is edited. The file
   carries the two SPDX lines every `.rs` file of this workspace carries.
2. Implement `Gate` (`src/gate.rs`) on a unit struct and expose it:

   ```rust
   pub struct MyGate;

   /// The gate, as the registry finds it.
   pub const GATE: &dyn Gate = &MyGate;

   impl Gate for MyGate {
       fn python(&self) -> &'static str {
           "scripts/lib/my_gate.py"
       }
       fn check(&self, cx: &Context) -> Report { ... }
       fn selftest(&self, cx: &Context) -> Report { ... }
   }
   ```

   `python()` is the script's path from the root. The gate's name (its command-line word and
   its file's stem) is derived from it; a test (`gates::tests`) fails when the two disagree.
3. The command line. A port states its script's argparse as a table in `Gate::cli`
   (`wz_corpus::argparse::Cli`: the description, each `add_argument` as an `Arg` in the
   script's order, each mutually exclusive group, the epilog), copying every string from the
   script; `argparse` reads the argv and prints help, usage and every `ap.error` text as
   CPython 3.12 does. The default `Gate::main` parses with it, then runs `--selftest`, `--list`
   (with `fn lists() -> true`) or `--check`, and gives the script's own `ap.error` when none is
   given. A script whose `main` does more overrides `main(&self, cx, argv)` too, parses with
   `self.cli()` and calls `Cli::error` for its own `ap.error`; `argv` is the script's argv
   without the program name. A script that `run-ci.sh` or the hook runs with arguments other than `--check` overrides `check_args`, which `run` and
   `parity --all` use.
4. Exit codes. `Report::code` is the script's exit code, whatever it is: 0, 1, 2 for argparse,
   and any other the script returns (some exit 3). Keep every one.
5. Messages. Keep every line's wording, its stream (stdout or stderr) and its order. `parity`
   compares bytes; a reworded line is a parity failure, not a style choice.
6. Every Python `--selftest` fixture becomes a named cargo test in the file's `tests` module,
   with the same inputs and the same assertions, so `cargo test -p wz-verify <module>` runs
   them. Keep `--selftest` itself too: it prints what the script prints when it passes.
7. Python semantics. Where the output depends on Python's behaviour, use the shared ports in
   `wz-corpus`, never the nearest Rust function:
   - `re` (match, search, fullmatch, sub, finditer, flags, `\w`, `$` before a final newline):
     `wz_corpus::pyre`. Use `pyre` wherever a match decides a finding or a printed line; the
     `regex` crate is not `re`.
   - `str.strip`/`split`/`splitlines`, `os.path`, `json.dumps`, `repr` of a string:
     `wz_corpus::py` (and `crate::text` for the gates' own `repr` of lists and tuples).
   - Python source read as syntax: `wz_corpus::pyparse` and `ast`; YAML: `wz_corpus::yaml`;
     a shell script's functions: `wz_corpus::shell`.
   - `xml.etree.ElementTree.fromstring` / `parse` and the `ParseError` text they raise:
     `wz_corpus::xml::fromstring` (a `str`) and `xml::parse` (bytes). A document it does not
     model (a non-ASCII name in UTF-8, an encoding expat leaves to Python's codecs, an entity
     expansion past its bounds) is `XmlError::Unsupported`, never a guess.
8. Inputs. Read through the one `Corpus` of the process (`cx.corpus()`), never the disk or a
   process of your own, so gates run together share one read of everything:
   - Rust sources: `SourceFile::stripped` (comments blanked by the language's lexer, where the
     Python used `rust_comments.strip_comments`), `syntax`, `Corpus::test_only_files`.
   - TOML: `Corpus::toml(path)` (tomllib's tables, keys in file order). JSON:
     `Corpus::json(path)` (`json.loads` of the file's bytes: keys in file order, numbers as
     written; what it refuses that Python reads is listed at `py::json_loads`). A file's
     SHA-256: `Corpus::sha256(path)` (`hashlib.sha256(bytes).hexdigest()`); of other bytes,
     `py::sha256_hex`.
   - `cargo metadata`: `Corpus::cargo_metadata(dir, args)`, with the directory the script ran
     cargo in and its exact arguments; it runs once per directory and argument list per process
     and hands back the exit code, both streams and the parsed JSON.
   - `cargo tree`: `Corpus::cargo_tree(dir, args)`, held the same way (once per directory and
     argument list per process, exit code and both streams).
   - Any other file: `Corpus::text(path)` / `read(path)`; git's listing: `Corpus::entries`.
   - A submodule's files (`vendor/zenoh-pico`, `vendor/sce`): `Corpus::submodule(path)`, a
     corpus of the submodule's own HEAD, or none when it is not checked out, where the script
     says so.
   - A tree outside the repository (the pinned upstream checkout): `Corpus::external(root)`
     through `Tracer::outside(<what>).tree(root)` (the anchor gate's `Pin::tree` for the pinned
     checkout), read through git when `root` is a checkout's top level and by a walk of the disk
     otherwise, once per root per process. The gate that reads it decides which root.
   - Anything else the run reads (rule 5): through the context's tracer.
9. Differences. A difference you cannot or should not remove (the Python is wrong for Rust, an
   input it reads that the corpus reads otherwise) is listed, numbered, in the file's `//!` doc
   comment, with the case that shows it. A difference not listed there is a defect of the port.
10. Verify: `bx -- cargo check --manifest-path tools/wz-verify/Cargo.toml -p wz-verify` and
    `bx -- cargo test --manifest-path tools/wz-verify/Cargo.toml -p wz-verify <module>`; format
    the file with `rustfmt --edition 2021 wz-verify/src/gates/<module>.rs` (`cargo fmt` reaches
    only the modules it finds through `mod` declarations, and the registry declares the gates
    inside an `include!`). The main session runs `wz-verify parity <module>` against the
    script on the real tree. Parity reproduces the production invocation, `python3
    scripts/lib/<module>.py ARGS` with the root as the working directory, as `run-ci.sh` calls it.
11. Drivers stay outside. A mode of a script that drives a tool over build outputs (`objdump`,
    `nm`, `size`, an ELF or image reader) is not ported: wz-verify reads the tree, never a build.
    The port refuses that mode with exit 2 and one line on stderr that names the script still
    serving it (`<prog>: error: --elf is served by scripts/lib/<module>.py`), and its own
    selftest covers the refusal. Its row in the table below says which modes stay with the
    script.

## Wiring a ported gate

Wiring is a change of its own, after the port has landed and its parity has been shown on the
port's commit against the whole script. It follows five rules, in this order.

1. One entry point. Every hook, lane and script runs a wired gate as
   `bash scripts/wz-verify.sh <module> [ARGS...]`, with the script's own arguments. The entry
   point builds wz-verify incrementally (`cargo build --release --locked`, into a target directory
   under the artifact root) and runs the binary from the repository root. A build that fails ends
   the call with cargo's message and a non-zero exit; nothing falls back to the script, and no
   caller names the binary's path.
2. Every call site switches in the same change. Find them with `git grep -n <module>` outside the
   atomic store: the hook, each `scripts/run-ci.sh` leg including the `.selftest` one,
   `scripts/append-round.sh` and any other script. A mode a caller uses that the port lacks is
   ported first, with named tests; the selftest leg runs the port's `--selftest`. A pattern of the
   port that reads a call site (the anchor gate's `RESOLVE_WIRED`) moves to the new spelling with
   its fixtures. The gate's `Gate::wired` returns `true`, so `parity --all` leaves it out and
   `parity <module>` refuses it: its script is no longer a gate.
3. One authority. The rule, the ratchets, the budgets and the selftest are the port's alone. The
   script keeps only what other modules import from it, under a header that names the port as the
   gate and says the file stays only for those importers until they are ported; a function they
   need keeps its minimal closure, named in that header. A script nothing imports is deleted. A
   gate whose script borrows the wired gate's machinery is ported first, onto the port's `pub`
   functions, so no reader of the retired machinery is left in Python. A script that stays is a
   row of `scripts/lib/retired-scripts.tsv`, held by the port `retired_script_gate`: a table
   lanes add rows to stays in one place, either the port or a module-level assignment of the
   script that the port reads from the script's syntax and the row names as data, and any other
   edit of the script outside its `__main__` block moves the row's digest and is refused, by the
   pre-push hook of the landing, until it is carried into the port.
   A sweep that grades scripts (`bump_sweep.py`) runs a script of the register as its port.
   Text taken out of the script can move a count of a gate that reads the whole tree (an
   upstream path, or a file name with a line number, in a comment); what it takes out is said by
   nothing, and what it adds refuses the landing (`scripts/lib/held_counts.py`). A gate that counts
   (`Gate::counts`) says what the count reads where that is less than its run does
   (`Gate::count_reads`): a landing that moves none of it is told main's count and makes none.
4. Bookkeeping agrees, each in its own terms, and no exemption list grows. The hook's
   default-region table (the port `hook_default_region_gate`) names the call by
   `scripts/wz-verify.sh` and the module. A script whose selftest is gone leaves
   `docs/deterministic-tests/python-system-layer.tsv`. The lane digest reaches the wz-verify
   sources through the cargo call of `scripts/wz-verify.sh`, which is written on one line so its
   reader sees the manifest and the package. The work list below marks the gate `wired`.
   A gate that reads each file by itself keeps what a file gave it (`Context::of_files`,
   `Parts::of_asked`), by the file and by the gate's sources, so a landing reads the files it moved.
   What the reading takes beside the file is the question it is asked with and part of that name;
   the reading is handed nothing else, and a test holds one told again equal to a fresh one.
5. A gate whose output a lane captures (`x="$(bash scripts/wz-verify.sh <module>)"`) declares what
   a run of it reads beside the binary's sources: `pub const READS: Reads` in its port, returned by
   `Gate::reads`, in four fields written in this order: `graph` (whether it asks cargo about the
   graph), `paths` (the paths of the tree it reads, a directory covering what is under it and `""`
   the whole tree), `env` (the variables of the environment it reads) and `outside` (what it reads
   beyond the tree, by the name its reader gives: `wz_corpus::trace::LOCATION`, `CLOCK`, a pinned
   checkout). The plan reads that declaration from the port's file (`lane_digest.gate_reads` and
   `wz-plan`'s `gate_reads`) to key the run, and keeps what it printed while nothing it reads moves;
   a lane that runs the gate reads the same paths. A variable outside `WZ_*`, `CARGO*` and
   `RUST*`, which the plan does not key, makes the run unkeyed, and the plan says so for that
   gate; what lies outside the tree is named, not keyed. It is the one list of them: no reader keeps
   its own, and `wz-verify list` shows it. A gate that declares nothing is run again by every plan
   that captures it.

   The declaration is held to what the run does. Every run (`wz-verify <module>`, `run`, `parity`)
   is traced: each read of the corpus, of the environment, of the clock and of what lies outside
   the tree is recorded (`wz_corpus::trace`), and a run that read something its `READS` does not
   cover prints `gate <name> read <what> outside its READS`, one line for each, and fails.
   `wz-verify trace <module> [ARGS...]` prints what one run read, one `<kind> <what>` line each,
   to write a declaration from. The tracer is the only way to read: `clippy.toml` refuses
   `std::fs`'s readers, `Path::exists` and its kin, `std::env`, `Command::new`,
   `SystemTime::now` and the corpus constructors of another tree in `wz-verify`, so a read that
   would escape the record does not build. Read the tree through `cx.corpus()`; the environment
   through `cx.tracer().var`; the clock through `now`; the working directory through
   `current_dir`; anything beyond the tree (a file a flag names, a program, another checkout)
   through `cx.tracer().outside(<what>)`, whose `<what>` is a `const` of the port that names
   it; another tree read as a whole through `outside(<what>).work_tree(root)` or
   `cx.elsewhere(root, <what>)`, whose reads are recorded as reads of `<what>`. A selftest's own
   scratch directory is read through `outside` too, under a name that says it is the selftest's.

   A selftest drives its rules over fixtures and reads of the tree only what its own lists name,
   so a port whose check reads more declares its selftest apart: `pub const SELFTEST_READS:
   Reads`, in the same form, returned by `Gate::selftest_reads`. A run whose words are
   `--selftest` alone is held to it (`gate::declared_reads`) and keyed by it; every other run,
   `--selftest --check` too, is held to `READS`, which covers the selftest as well. The plan reads
   it the same way (`lane_digest._selftest_alone`), so a word it cannot read beside the mode (a
   redirection's descriptor, an expansion) keys the run by `READS`. The run over this repository
   (`reads_only_what_it_declares::<module>`) prints the declaration that covers the selftest alone.
   Its `ok` is no verdict on the tree: a gate that refuses the tree passes it, and says so on stderr.

## Patterns the backtracking VM still runs

`wz_corpus::pyre` runs a pattern on the regex crate's automata whenever its syntax tree can be
written with no look-around: `\b`, `\B`, `$` outside MULTILINE and every look-around one character
wide (`(?=C)`, `(?!C)`, `(?<=C)`, `(?<!C)` with `C` a class or single characters, maybe with `\Z`,
`$` or `^`) become conditions on the characters beside a place (`pyre/bound.rs`). A pattern
whose top-level branch opens with a wider fixed-width look-behind is searched branch by branch.
Only what neither can write runs on fancy_regex's VM. Its search is not run over the text:
the pattern with each look-around and boundary read as true and each backreference as any text
runs on the automata, and the VM runs anchored at each place a match of that starts, leftmost
first, until one matches. Every match of the pattern starts at such a place, so the answer is
the VM's own, and its step limit bounds the work at one place rather than over the whole text;
a pattern the crate cannot read even so (an atomic group, a conditional) is searched by the VM
over the text, where a long search can reach the limit, an error rather than an answer. These
are the patterns of `wz-verify/src` left on the VM (found by grep
of `(?=`, `(?!`, `(?<=`, `(?<!` and backreferences), each with what it needs:

| Where | Pattern | Why the VM |
|---|---|---|
| `gates/artifact_root_lint.rs` | `(?<!-f)` inside a group | a look-behind two characters wide, not at a branch's start |
| `gates/released_port_gate.rs` | `\b{recv}\b(?!\s*\.)` | a look-ahead over a run of spaces |
| `gates/store_reader_lane_lint.rs` | `^(?!\s*#)`, `^  (?=[a-zA-Z0-9_-]+:\s*$)` | look-aheads over runs |
| `gates/mutation_ratchet_gate.rs`, `gates/zenoh_c_archive_arm.rs` | `(?=^\[\|\Z)` | a look-ahead that reads a line start and a character |
| `gates/foreign_query_readiness_gate.rs` | `(?:[^"]\|"(?!#))*` | a look-ahead at the end of a repeated body, whose next character is the next count's or what follows |
| `gates/capi_replay_vocabulary.rs`, `gates/unsequenced_probe_lint.rs` | `\1` | a backreference |
| `gates/denied_term_lane_gate.rs` | `(?!--)` | a look-ahead two characters wide |
| `gates/crossimpl_corpus.rs` | `(?=(?:pub )?fn \|impl\b)`, `,(?![^()\[\]<>]*[)\]>])` | look-aheads over words and runs |
| `gates/literal_key_gate.rs` | `\b(?!\s*[!(])`, `(?!mut\b)` | look-aheads over a run and a word |
| `gates/test_double_knob_gate.rs` | `\b(?!\s*(?:...)?=[^=])`, `\b(?!\s*=[^=])` | look-aheads over runs |
| `gates/upstream_citation_anchor_gate.rs` | `(?!:\d)`, `(?![\w-]\|\.\w)` | look-aheads two characters wide (searched per token, as its header says) |
| `gates/deterministic_test_layer_gate.rs` | `(?<![A-Za-z0-9_:])(?<![^.]\.)` | a second look-behind two characters wide |

A `\b` the rewrite cannot place (one after a repetition that can read nothing, with no fixed
character on either side, such as `(?:a?)*\b`) also runs on the VM; no gate's pattern has one. A
look-around one character wide inside a repetition whose counts end in characters it reads
apart (`(?:(?<=a)b|(?<!a)a)+`) runs there too; no gate's pattern has one either.

## The work list

Every gate script `scripts/run-ci.sh` or `.githooks/pre-push` names
(`grep -ohE 'scripts/lib/[a-z0-9_]+\.py' scripts/run-ci.sh .githooks/pre-push | sort -u`), and
the wired gates they run through `scripts/wz-verify.sh`, with what it reads. Status is `not`,
`ported` (the port has landed, the script is still the gate) or `wired` (the port is the gate). "What it reads" is found by grep of the script and of the `scripts/lib`
modules it imports, transitively: `yes` is the script itself, `via m` a module it imports. It
is where to start reading, not a proof; a port confirms it against the script.

- Rust corpus: `rust_comments` (the comment-stripped Rust sources).
- run-ci.sh: the text of `scripts/run-ci.sh`, named as a path.
- cargo metadata: a `cargo metadata` run.
- TOML, JSON, MD: `tomllib`, `json.load(s)`, a `.md` path.
- Atomic store: `docs/.atomic/workspace.atomic.json` or `mnemosyne-cli`.
- Other: `.rs` files read as plain text, other `git` or `cargo` runs, YAML, ELF tools.

| Script (`scripts/lib/<module>.py`) | Rust corpus | run-ci.sh | cargo metadata | TOML / JSON / MD | Atomic store | Other | Status |
|---|---|---|---|---|---|---|---|
| `abi_stamp_gate` |  |  |  | JSON (via) |  | .rs text (via), git (via), ELF tools (via) | not |
| `accept_deadline_lint` |  |  |  |  |  | .rs text | wired |
| `accessor_reach_census` |  |  |  |  |  | cargo, ELF tools | not |
| `admin_node_stream_steps` |  |  |  |  |  | .rs text | not |
| `admin_node_verdict` |  | via zephyr_board_table_gate |  | JSON, MD | via zephyr_board_table_gate, atomic_ledger | .rs text | not |
| `admin_tls_probe` |  |  |  |  |  |  | not |
| `allfeat_clippy_plan` |  |  | yes | JSON |  | cargo | wired |
| `analysis_surface_config_free` | via analysis_surface_parity |  | yes | JSON |  | .rs text, git, cargo | wired |
| `analysis_surface_parity` | yes |  |  |  |  | .rs text, git | wired |
| `anyke_reader_gate` |  |  |  |  |  | .rs text, git | wired |
| `apfull_membership` |  |  | yes | JSON |  | cargo | not |
| `apt_package_census` |  | yes | yes | JSON, MD | yes | cargo | not |
| `armed_oracle_census` |  | yes |  |  |  | .rs text, cargo | wired |
| `armed_skip_guard` |  |  |  |  |  | .rs text, git | wired |
| `artifact_filenames` |  |  |  | JSON |  |  | not |
| `artifact_reap` |  |  |  |  |  | .rs text, cargo | not |
| `artifact_root` |  |  |  |  |  |  | wired |
| `artifact_root_lint` |  | yes |  |  |  | .rs text, git | wired |
| `atom_test_graph` | yes |  | yes | JSON |  | .rs text, cargo | wired |
| `atomic_ledger` |  |  |  | JSON | yes |  | wired |
| `atomic_store_merge` |  |  |  | JSON | yes |  | not |
| `attachment_capacity_witness_gate` |  |  |  |  |  | .rs text | wired |
| `barrier_needle_gate` | yes | via silent_skip_gate |  |  |  | .rs text, git | wired |
| `binary_freshness_lint` |  |  |  |  |  | .rs text | not |
| `bounded_output_parity` |  |  |  |  |  | .rs text | wired |
| `build_evidence_lint` |  |  | yes |  |  | git | wired |
| `build_normalization` |  |  | yes | JSON, MD |  | .rs text, git, cargo | not |
| `bump_sweep` | via gate_reason_claims | via zenoh_c_archive_arm, zenoh_c_census_arm_reach, ... | via wz_config, upstream_switch_map, ... | TOML (via), JSON (via), MD (via) | via zenoh_c_archive_arm, upstream_citation_anchor_gate, ... | .rs text (via), git, cargo (via), ELF tools (via) | not |
| `c1cn_part_binding` |  |  |  |  |  | YAML | wired |
| `cache_prune` |  |  |  | JSON |  |  | not |
| `capability_cost_gate` | via gate_reason_claims | via nondefault_feature_legs_gate, upstream_citation_anchor_gate | via wz_config, build_normalization, ... | TOML, JSON, MD (via) | via upstream_citation_anchor_gate, gate_reason_claims | .rs text, git, cargo, ELF tools | not |
| `capacity_text_gate` | via gate_reason_claims | via upstream_citation_anchor_gate, nondefault_feature_legs_gate | via wz_config, upstream_switch_map, ... | TOML (via), JSON, MD (via) | via upstream_citation_anchor_gate, gate_reason_claims | .rs text (via), git (via), cargo (via), ELF tools | not |
| `capi_abi_baseline_gate` | via gate_reason_claims | via upstream_citation_anchor_gate, nondefault_feature_legs_gate | via pico_windows_package, wz_config, ... | TOML (via), JSON, MD (via) | via upstream_citation_anchor_gate, gate_reason_claims | .rs text, git, cargo (via), ELF tools | not |
| `capi_abi_pin` |  |  |  |  |  | ELF tools | wired |
| `capi_bound_names` |  |  |  |  |  |  | not |
| `capi_c_abi_pin` |  |  |  |  |  | .rs text (via), git (via), ELF tools | not |
| `capi_c_abi_provenance` |  |  |  |  |  | .rs text | wired |
| `capi_c_config_surface` |  |  |  |  |  |  | not |
| `capi_c_config_verdict_population` |  |  |  |  |  | .rs text, git | wired |
| `capi_c_coverage` |  |  |  |  |  | ELF tools | not |
| `capi_c_wz_door_header` |  |  |  |  |  | .rs text, git | wired |
| `capi_header_subsumption` |  |  |  | JSON |  |  | not |
| `capi_library_build` | via gate_reason_claims | via nondefault_feature_legs_gate, upstream_citation_anchor_gate | yes | TOML (via), JSON, MD (via) | via upstream_citation_anchor_gate, gate_reason_claims | .rs text (via), git (via), cargo, ELF tools (via) | not |
| `capi_replay_abi_pin` |  |  |  |  |  | ELF tools | not |
| `capi_replay_vocabulary` |  |  |  |  |  | .rs text | wired |
| `capi_unknown_value_policy` |  |  |  |  |  |  | not |
| `capture_anonymise` |  |  |  | JSON |  |  | not |
| `cdylib_soname_gate` |  |  | yes | JSON |  | cargo, ELF tools | not |
| `census_arm_gate_lint` |  |  |  |  |  | .rs text | wired |
| `census_shard_plan` |  |  |  |  |  |  | wired |
| `changed_crate_packages` |  | yes |  |  | yes | .rs text, git | not |
| `changed_gate_selftests` |  |  |  |  |  | .rs text, git | not |
| `claude_md_upstream_pin_gate` |  |  |  | MD |  | .rs text | wired |
| `close_reason_gate` | yes | via upstream_citation_anchor_gate, nondefault_feature_legs_gate | via upstream_feature_census, upstream_switch_map, ... | TOML (via), JSON (via), MD (via) | via upstream_citation_anchor_gate, gate_reason_claims | .rs text, git (via), cargo (via), ELF tools (via) | wired |
| `completeness_gate` | via atom_test_graph, gate_reason_claims | yes | via wz_config, atom_test_graph, ... | TOML (via), JSON, MD (via) | via depth_axis_census, upstream_citation_anchor_gate, ... | .rs text, git (via), cargo (via), YAML (via), ELF tools (via) | wired |
| `config_key_fixture_gate` | yes | yes |  | JSON (via) |  | .rs text, cargo (via) | wired |
| `cookie_carrier_gate` | yes | via upstream_citation_anchor_gate, nondefault_feature_legs_gate | via upstream_feature_census, upstream_switch_map, ... | TOML (via), JSON (via), MD (via) | via upstream_citation_anchor_gate, gate_reason_claims | .rs text, git (via), cargo (via), ELF tools (via) | wired |
| `coop_critical_section_gate` | yes |  | yes | JSON (via) |  | .rs text, cargo (via) | wired |
| `coverage_floor_gate` |  |  | via verify_plan | JSON |  | .rs text, cargo (via) | wired |
| `crossimpl_audit` |  | yes |  | JSON |  | .rs text (via), cargo (via) | not |
| `crossimpl_corpus` |  |  |  |  |  | .rs text | wired |
| `datagram_half_lint` |  |  |  |  |  | .rs text | wired |
| `debt_plane_census` |  |  |  | MD | yes | .rs text | not |
| `decline_arming_gate` |  | yes |  | MD |  | git, YAML | wired |
| `deepenable_audit` | yes |  |  | JSON |  | .rs text | not |
| `denied_term_lane_gate` |  | yes |  |  |  | .rs text, git | wired |
| `deny_diagnostic_gate` |  |  |  |  |  | .rs text | wired |
| `deploy_sessions` |  |  |  | JSON |  | YAML | not |
| `depth_axis_census` | via atom_test_graph, gate_reason_claims | via upstream_citation_anchor_gate, nondefault_feature_legs_gate | via atom_test_graph, upstream_feature_census, ... | TOML, JSON, MD (via) | yes | .rs text, git, cargo (via), ELF tools (via) | wired |
| `deterministic_test_layer_gate` | yes |  |  |  |  | .rs text, git | wired |
| `differential_literal_gate` |  |  |  |  |  | .rs text | wired |
| `discard_site_lint` |  |  |  |  |  | .rs text | wired |
| `discarded_evidence_lint` |  |  |  |  |  | .rs text | wired |
| `dissect_feature_census` |  |  | yes | TOML, JSON |  | cargo | wired |
| `dissect_label_census` |  |  |  |  |  | .rs text | wired |
| `dissect_name_census` | yes |  |  |  |  | .rs text | wired |
| `doc_feature_sets` |  |  | yes | JSON |  | .rs text, cargo | wired |
| `doc_merge_gate` | yes |  |  |  |  | .rs text, git | wired |
| `doc_revision_consumer_pin` |  |  |  |  |  | .rs text | wired |
| `doclink_dependents` |  |  |  |  |  | .rs text, git | wired |
| `drop_in_header_gate` | via gate_reason_claims | via upstream_citation_anchor_gate, nondefault_feature_legs_gate | via upstream_switch_map, pico_windows_package, ... | TOML (via), JSON (via), MD (via) | via upstream_citation_anchor_gate, gate_reason_claims | .rs text (via), git (via), cargo (via), ELF tools (via) | not |
| `duplicate_module_lint` |  |  |  |  |  | .rs text | wired |
| `elf_facts` |  |  |  | JSON |  |  | not |
| `ensure_zenohd_at_pin` |  |  |  | JSON (via) |  | git | not |
| `expired_blocker_lint` |  |  |  |  |  | .rs text | wired |
| `ext_identity_gate` |  |  |  |  |  | .rs text, git | wired |
| `facade_forward_gate` |  |  | yes | TOML, JSON |  | cargo | wired |
| `fact_owner_gate` |  |  |  | JSON, MD |  | .rs text | wired |
| `facility_trace` | via gate_reason_claims | via upstream_citation_anchor_gate, nondefault_feature_legs_gate | via wz_config, upstream_switch_map, ... | TOML (via), JSON, MD (via) | via upstream_citation_anchor_gate, gate_reason_claims | .rs text (via), git (via), cargo (via), ELF tools (via) | not |
| `family_notice_gate` | via gate_reason_claims | via upstream_citation_anchor_gate, nondefault_feature_legs_gate | via upstream_feature_census, upstream_switch_map, ... | TOML (via), JSON (via), MD (via) | via upstream_citation_anchor_gate, gate_reason_claims | .rs text, git, cargo (via), ELF tools (via) | not |
| `feature_closure` |  | yes |  |  |  | cargo | not |
| `feature_gate_diagnostic` |  |  | yes | TOML, JSON |  | .rs text, cargo | not |
| `feature_public_surface_census` | via gate_reason_claims | via upstream_citation_anchor_gate, nondefault_feature_legs_gate | yes | TOML (via), JSON, MD (via) | via upstream_citation_anchor_gate, gate_reason_claims | .rs text, git, cargo, ELF tools (via) | not |
| `flag_precondition_gate` | yes |  |  |  |  | .rs text | wired |
| `footprint_attribution` |  |  |  |  |  | ELF tools | not |
| `foreign_query_readiness_gate` |  |  |  |  |  | .rs text, git | wired |
| `framing_refusal_reachability_gate` |  |  |  |  |  | .rs text | wired |
| `fuzz_seeds` |  |  | via verify_plan | JSON (via) |  | .rs text, cargo (via) | wired |
| `gate_ledger` | via gate_reason_claims | yes | via lane_digest, lane_graph, ... | TOML (via), JSON, MD (via) | via lane_decl, upstream_citation_anchor_gate, ... | .rs text (via), git, cargo (via), YAML (via), ELF tools (via) | not |
| `gate_provenance_lint` |  |  |  |  | yes |  | not |
| `gate_reason_claims` | yes |  |  | JSON | yes | .rs text, git | wired |
| `gate_test_pin_lint` |  | yes |  |  |  | .rs text | wired |
| `genuine_axis_witness_gate` |  |  |  |  |  | .rs text | wired |
| `git_tree` |  |  |  | MD |  | git | not |
| `grading_pin_ratchet` |  |  |  | JSON | yes |  | wired |
| `home_path_range_gate` |  |  |  |  | yes | git | wired |
| `hook_default_region_gate` |  | yes |  |  |  |  | wired |
| `hook_gate_boundary_gate` |  |  |  |  | yes |  | wired |
| `hook_graded_surface_gate` |  |  | yes |  | yes |  | wired |
| `hook_script_reference_gate` |  |  |  |  |  | git | wired |
| `host_lock_gate` | yes |  | via cargo_workspaces, doc_feature_sets | JSON (via) |  | .rs text, cargo | wired |
| `hosted_cancelled_kind` |  |  |  |  |  |  | not |
| `hosted_pending_kind` |  |  |  | JSON |  |  | not |
| `inline_copies_gate` | via gate_reason_claims | via upstream_citation_anchor_gate, nondefault_feature_legs_gate | via build_normalization, pico_windows_package, ... | TOML (via), JSON, MD (via) | via upstream_citation_anchor_gate, gate_reason_claims | .rs text, git (via), cargo (via), ELF tools (via) | not |
| `install_zenoh_c_inputs_selftest` |  |  |  |  |  | git | not |
| `inventory_denominator_lint` |  |  |  |  | yes |  | not |
| `job_budget_binding` |  |  |  |  |  | YAML | wired |
| `json_integer_cell_gate` |  |  |  |  |  | .rs text | wired |
| `kit_size_delta` |  |  |  | JSON (via) |  | ELF tools | not |
| `lane_build_restore_gate` |  | yes |  |  |  |  | wired |
| `lane_decl` | via gate_reason_claims | via upstream_citation_anchor_gate, nondefault_feature_legs_gate | via wz_config, upstream_switch_map, ... | TOML (via), JSON (via), MD (via) | yes | .rs text (via), git (via), cargo (via), ELF tools (via) | not |
| `lane_decline_read` |  | yes |  |  |  |  | wired |
| `lane_digest` | via gate_reason_claims | yes | yes | TOML (via), JSON, MD | via lane_decl, upstream_citation_anchor_gate, ... | .rs text, git (via), cargo, YAML, ELF tools (via) | not |
| `lane_feature_membership_gate` | via guarded_count_gate, count_guard_lint | yes | via guarded_count_gate | TOML, JSON (via) |  | .rs text, git (via), cargo (via) | wired |
| `lane_graph` |  |  | yes | MD |  | .rs text, git (via) | not |
| `lane_input_closure` | via gate_reason_claims | yes | via lane_digest, lane_graph, ... | TOML (via), JSON (via), MD | via lane_decl, upstream_citation_anchor_gate, ... | .rs text, git (via), cargo, YAML (via), ELF tools (via) | not |
| `lane_locality_claim_gate` |  |  |  | JSON | yes |  | wired |
| `lane_reach_gate` |  | yes |  |  |  | .rs text | wired |
| `lanes_gate` | via gate_reason_claims | yes | via lane_graph, wz_config, ... | TOML (via), JSON (via), MD | via lane_decl, upstream_citation_anchor_gate, ... | .rs text (via), git (via), cargo (via), YAML, ELF tools (via) | not |
| `layer_direction_gate` | yes |  | yes |  |  | .rs text | wired |
| `layer_e_oracle_scope_gate` |  | yes |  |  |  | .rs text | not |
| `limit_read_gate` | yes | via upstream_citation_anchor_gate, nondefault_feature_legs_gate | via wz_config, upstream_switch_map, ... | TOML (via), JSON (via), MD (via) | via upstream_citation_anchor_gate, gate_reason_claims | .rs text, git (via), cargo (via), ELF tools (via) | wired |
| `link_drop_disposition_gate` | yes |  |  |  |  | .rs text | wired |
| `link_policy_table` |  |  |  | JSON |  |  | wired |
| `literal_key_gate` |  |  |  | TOML |  | .rs text, git | wired |
| `literal_wire_flag_lint` |  |  |  |  |  | .rs text | wired |
| `log_facade_gate` | yes |  | via cargo_workspaces, doc_feature_sets | JSON (via) |  | .rs text, cargo (via) | wired |
| `logic_census_coverage_gate` |  |  |  | MD |  | .rs text, git | wired |
| `loop_milestone` |  |  |  | JSON | yes | git | not |
| `mcast_egress_callers_gate` |  |  | yes | TOML, JSON |  | .rs text, git, cargo | wired |
| `merge_tests` |  |  |  |  |  | .rs text, git | not |
| `message_catalog` | via gate_reason_claims | via upstream_citation_anchor_gate, nondefault_feature_legs_gate | via wz_config, upstream_switch_map, ... | TOML (via), JSON, MD (via) | via upstream_citation_anchor_gate, gate_reason_claims | .rs text, git (via), cargo (via), ELF tools (via) | not |
| `message_catalog_map` | via gate_reason_claims | via upstream_citation_anchor_gate, nondefault_feature_legs_gate | via wz_config, upstream_switch_map, ... | TOML (via), JSON (via), MD (via) | via upstream_citation_anchor_gate, gate_reason_claims | .rs text (via), git (via), cargo (via), ELF tools (via) | not |
| `message_producer_lint` |  |  |  |  |  | .rs text | wired |
| `multicast_address_collision_gate` |  |  |  |  |  | .rs text | wired |
| `multicast_stop_wiring_gate` |  |  |  |  |  | .rs text, git | wired |
| `mutation_ratchet_gate` |  |  |  | JSON |  | .rs text | wired |
| `narrow_vle_read_census` |  |  |  |  |  | .rs text, git | wired |
| `nda_scan_selftest` |  |  |  |  | yes | git | not |
| `negotiated_axis_witness_gate` |  |  |  |  |  | .rs text | wired |
| `night_dispatch` |  |  |  | JSON |  |  | not |
| `no_allocator_link_gate` |  |  | yes | JSON |  | .rs text, cargo, ELF tools | not |
| `no_heap_ratchet_gate` | via gate_reason_claims | via upstream_citation_anchor_gate, nondefault_feature_legs_gate | via wz_config, upstream_switch_map, ... | TOML (via), JSON, MD (via) | via upstream_citation_anchor_gate, gate_reason_claims | .rs text, git (via), cargo (via), ELF tools (via) | wired |
| `no_panic_gate` | via gate_reason_claims | via upstream_citation_anchor_gate, nondefault_feature_legs_gate | via wz_config, build_normalization, ... | TOML (via), JSON, MD (via) | via upstream_citation_anchor_gate, gate_reason_claims | .rs text (via), git (via), cargo (via), ELF tools | not |
| `nondefault_feature_legs_gate` |  | yes |  | MD |  | .rs text | wired |
| `nostd_workspace_members` |  |  | yes | JSON |  | cargo | wired |
| `offline_build` |  |  | yes | JSON |  | .rs text, git, cargo | not |
| `one_sided_wait_lint` |  |  |  |  |  | .rs text | wired |
| `oracle_pin_gate` |  |  |  | JSON |  |  | wired |
| `oracle_provenance_gate` |  |  |  |  |  | .rs text | wired |
| `oracle_store` |  |  |  | JSON (via) |  | git (via) | not |
| `out_source_hash_gate` |  |  |  |  |  | git | not |
| `own_space_witness_lint` |  |  |  |  |  | .rs text | wired |
| `packet_fixture_lint` |  |  |  |  |  | .rs text | wired |
| `payload_measurement_lint` |  |  |  |  |  | .rs text | wired |
| `pico_ceiling_gate` |  |  |  | JSON |  | ELF tools | not |
| `pico_option_field_reader_gate` | via gate_reason_claims |  |  | JSON (via) | via gate_reason_claims | .rs text, git (via) | not |
| `pico_upstream_programs` | via gate_reason_claims | via upstream_citation_anchor_gate, nondefault_feature_legs_gate | via pico_windows_package, wz_config, ... | TOML (via), JSON, MD (via) | via upstream_citation_anchor_gate, gate_reason_claims | .rs text, git, cargo, ELF tools | not |
| `pico_windows_package` | via gate_reason_claims | via nondefault_feature_legs_gate, upstream_citation_anchor_gate | yes | TOML (via), JSON, MD | via upstream_citation_anchor_gate, gate_reason_claims | .rs text, git, cargo, ELF tools (via) | not |
| `pin_constant_binding_gate` | via gate_reason_claims |  |  | JSON (via) | via gate_reason_claims | .rs text (via), git (via) | not |
| `pinned_library_gate` | via gate_reason_claims | via nondefault_feature_legs_gate, upstream_citation_anchor_gate | yes | TOML (via), JSON, MD | via upstream_citation_anchor_gate, gate_reason_claims | .rs text, git, cargo, ELF tools | not |
| `platform_surface_matrix` | via gate_reason_claims | via upstream_citation_anchor_gate, nondefault_feature_legs_gate | yes | TOML (via), JSON, MD (via) | via upstream_citation_anchor_gate, gate_reason_claims | .rs text, git (via), cargo, ELF tools (via) | wired |
| `platform_trigger_paths_gate` |  |  | yes | JSON |  | cargo | wired |
| `policy_read_gate` | yes |  |  |  |  | .rs text | wired |
| `prose_build_closure_gate` |  |  | yes |  | yes | .rs text, git | wired |
| `prose_dep_graph_gate` |  |  | yes | MD | yes | .rs text, git | not |
| `prose_feature_gate` |  | yes | yes | JSON, MD | yes | git, cargo | wired |
| `prose_named_identifier_gate` |  |  |  | MD | yes | .rs text, git | wired |
| `publish_selector_paths` |  |  |  |  |  | git | wired |
| `python_floor_lint` |  |  | yes | TOML |  |  | not |
| `python_selftest_determinism` |  |  |  |  |  | git | wired |
| `python_selftest_layer_gate` |  |  |  |  |  | git | wired |
| `qemu_guest_clock_gate` | yes |  |  | MD |  | .rs text, git | wired |
| `reason_citation_gate` |  |  |  | JSON | yes | .rs text, git | not |
| `reason_review_pin_gate` | via atom_test_graph, gate_reason_claims | via upstream_citation_anchor_gate, nondefault_feature_legs_gate | via atom_test_graph, upstream_feature_census, ... | TOML (via), JSON, MD | via depth_axis_census, upstream_citation_anchor_gate, ... | .rs text, git, cargo (via), ELF tools (via) | not |
| `reduced_docs_gate` |  |  | yes | JSON |  | .rs text, cargo, ELF tools (via) | wired |
| `reduced_points_gate` |  |  | yes | JSON |  | .rs text, git, cargo, ELF tools (via) | not |
| `release_proof_ledger_gate` | via gate_reason_claims | via nondefault_feature_legs_gate, upstream_citation_anchor_gate | via upstream_switch_map, wz_config, ... | TOML (via), JSON (via), MD | via upstream_citation_anchor_gate, gate_reason_claims | .rs text, git (via), cargo (via), ELF tools (via) | not |
| `released_port_gate` | yes |  |  |  |  | .rs text, git | wired |
| `relicense_spdx` |  |  |  |  | yes | .rs text, git | wired |
| `replication_fingerprint_recipe_gate` | yes | via upstream_citation_anchor_gate, nondefault_feature_legs_gate | via upstream_feature_census, upstream_switch_map, ... | TOML (via), JSON (via), MD (via) | via upstream_citation_anchor_gate, gate_reason_claims | .rs text, git (via), cargo (via), ELF tools (via) | wired |
| `replication_log_funnel_gate` |  |  |  |  |  | .rs text | wired |
| `resource_budget_gate` |  |  |  | JSON |  | .rs text (via), ELF tools (via) | wired |
| `root_relative_exclusion_lint` |  |  |  |  |  | .rs text, git | wired |
| `round_descriptor` | via gate_reason_claims | via upstream_citation_anchor_gate, nondefault_feature_legs_gate | via wz_config, upstream_switch_map, ... | TOML, JSON (via), MD (via) | via upstream_citation_anchor_gate, gate_reason_claims | .rs text (via), git (via), cargo (via), ELF tools (via) | not |
| `round_fed_gate_reach` |  | yes |  |  | yes | .rs text, git | wired |
| `round_prose_shape` |  |  |  |  | yes |  | wired |
| `router_interest_qos_gate` |  |  |  |  |  | .rs text, git | wired |
| `runci_leg_ledger_gate` |  | yes |  |  |  |  | wired |
| `runci_plan` |  | yes |  |  |  | YAML | not |
| `runtime_mutable_surface_gate` | yes |  |  | JSON (via) |  | .rs text | not |
| `rust_api_surface` | via gate_reason_claims | via upstream_citation_anchor_gate, nondefault_feature_legs_gate | via upstream_feature_census, upstream_switch_map, ... | TOML (via), JSON, MD (via) | via upstream_citation_anchor_gate, gate_reason_claims | .rs text (via), git (via), cargo, ELF tools (via) | not |
| `rust_comments` |  |  |  |  |  | .rs text | wired |
| `sce_autoroll` |  |  |  | TOML, JSON, MD |  | .rs text, git | not |
| `sce_codegen_spawn_lint` |  |  |  |  |  | .rs text, git | wired |
| `sce_feature_model` |  |  | yes | JSON |  | cargo | wired |
| `scouting_socket_axis_census` |  |  |  |  |  | .rs text | wired |
| `script_exercise_census` |  | yes |  |  | via round_fed_gate_reach | .rs text (via), git | wired |
| `self_counted_table_gate` |  |  |  |  |  | .rs text | wired |
| `self_report_lint` |  |  |  |  |  | .rs text | wired |
| `serde_format_surface_gate` | via gate_reason_claims | via upstream_citation_anchor_gate, nondefault_feature_legs_gate | via upstream_feature_census, upstream_switch_map, ... | TOML (via), JSON (via), MD (via) | via upstream_citation_anchor_gate, gate_reason_claims | .rs text, git (via), cargo (via), ELF tools (via) | wired |
| `session_slot_bytes` |  |  | via no_allocator_link_gate | JSON |  | .rs text (via), cargo (via), ELF tools (via) | not |
| `shard_matrix_binding` |  |  |  |  |  | YAML | wired |
| `shipped_names` |  |  | via build_normalization | JSON (via), MD |  | .rs text, git (via), cargo (via) | not |
| `sibling_import_path_gate` |  |  |  | MD |  | git | not |
| `silent_skip_gate` | yes | yes |  |  |  | .rs text, git | wired |
| `size_ledger_gate` | via gate_reason_claims | via upstream_citation_anchor_gate, nondefault_feature_legs_gate | via build_normalization, pico_windows_package, ... | TOML (via), JSON, MD (via) | via upstream_citation_anchor_gate, gate_reason_claims | .rs text, git, cargo, ELF tools | not |
| `sn_resolution_words` |  |  |  |  |  | .rs text | wired |
| `soft_job_gate` |  |  | yes | JSON |  | git, YAML | wired |
| `solo_plane_page_lint` |  |  |  |  |  | .rs text | wired |
| `ssot_config_default_gate` |  |  |  | TOML |  | .rs text | wired |
| `ssot_generated_twin_gate` |  |  |  | TOML |  | .rs text, XML | wired |
| `ssot_second_form_gate` |  |  |  | TOML |  | .rs text | wired |
| `ssot_type_twin_gate` |  |  |  | TOML |  | .rs text | wired |
| `ssot_value_table_gate` |  |  |  | TOML |  | .rs text | wired |
| `stack_bound_gate` |  |  |  | JSON |  | .rs text, git, ELF tools | wired |
| `stack_frame_gate` |  |  |  |  |  | .rs text, ELF tools | wired |
| `stalled_run_watch` |  |  |  | JSON |  |  | not |
| `store_reader_lane_lint` |  | yes |  |  | yes |  | wired |
| `store_reason_citation_gate` | via gate_reason_claims, atom_test_graph | via upstream_citation_anchor_gate, nondefault_feature_legs_gate | via upstream_feature_census, upstream_switch_map, ... | TOML (via), JSON, MD (via) | yes | .rs text, git (via), cargo (via), ELF tools (via) | wired |
| `store_reasons_resolve` | via gate_reason_claims | via upstream_citation_anchor_gate, nondefault_feature_legs_gate | via upstream_feature_census, upstream_switch_map, ... | TOML (via), JSON, MD (via) | yes | .rs text, git (via), cargo (via), ELF tools (via) | wired |
| `stream_fault` |  |  |  |  |  |  | not |
| `subsystem_spawn_gate` | yes |  |  |  |  | .rs text | wired |
| `tcp_tuning_seam_gate` |  |  |  |  |  | .rs text | wired |
| `test_discipline_gate` |  | via lane_reach_gate, layer_e_oracle_scope_gate |  |  |  | .rs text | not |
| `test_double_knob_gate` |  |  |  |  |  | .rs text, git | wired |
| `text_owner_gate` |  |  |  | JSON |  | ELF tools | wired |
| `token_plane_parity_gate` | via atom_test_graph, gate_reason_claims | via upstream_citation_anchor_gate, nondefault_feature_legs_gate | via atom_test_graph, upstream_feature_census, ... | TOML (via), JSON (via), MD (via) | via upstream_citation_anchor_gate, gate_reason_claims | .rs text, git (via), cargo (via), ELF tools (via) | not |
| `totality_debt_gate` | yes |  |  | MD |  | .rs text | wired |
| `transport_stats_surface_gate` |  |  |  |  |  | .rs text | wired |
| `tree_citation_gate` |  |  |  | MD | yes | .rs text, git | wired |
| `tree_root` |  |  |  |  |  | git | not |
| `unguarded_test_filter_lint` |  | yes |  |  |  | cargo | wired |
| `unhonoured_kind_evidence_gate` | yes |  |  |  |  | .rs text, git | wired |
| `unsequenced_probe_lint` |  |  |  |  |  | .rs text | wired |
| `unwired_lane_lint` |  | yes |  |  |  |  | not |
| `upstream_carries_the_surface` | via deepenable_audit |  |  | JSON |  | .rs text (via) | not |
| `upstream_citation_anchor_gate` | via gate_reason_claims | yes | via upstream_feature_census, upstream_switch_map, ... | TOML (via), JSON (via), MD | yes | .rs text, git, cargo (via), ELF tools (via) | wired |
| `upstream_feature_census` | via gate_reason_claims | via upstream_citation_anchor_gate, nondefault_feature_legs_gate | yes | TOML (via), JSON, MD (via) | via upstream_citation_anchor_gate, gate_reason_claims | .rs text (via), git (via), cargo, ELF tools (via) | wired |
| `upstream_link_axis_gate` | via gate_reason_claims | via upstream_citation_anchor_gate, nondefault_feature_legs_gate | via upstream_feature_census, upstream_switch_map, ... | TOML (via), JSON (via), MD (via) | via upstream_citation_anchor_gate, gate_reason_claims | .rs text, git (via), cargo (via), ELF tools (via) | wired |
| `upstream_link_config_keys_gate` | yes | via upstream_citation_anchor_gate, nondefault_feature_legs_gate | via upstream_feature_census, upstream_switch_map, ... | TOML (via), JSON, MD (via) | yes | .rs text, git (via), cargo (via), ELF tools (via) | wired |
| `upstream_reads_the_surface` | via deepenable_audit, gate_reason_claims | via upstream_citation_anchor_gate, nondefault_feature_legs_gate | via upstream_feature_census, upstream_switch_map, ... | TOML (via), JSON (via), MD (via) | via upstream_citation_anchor_gate, gate_reason_claims | .rs text, git (via), cargo (via), ELF tools (via) | not |
| `upstream_release_distance` | via gate_reason_claims |  |  | JSON | via gate_reason_claims | .rs text (via), git | not |
| `upstream_switch_map` | via gate_reason_claims | via upstream_citation_anchor_gate, nondefault_feature_legs_gate | yes | TOML (via), JSON, MD (via) | via upstream_citation_anchor_gate, gate_reason_claims | .rs text, git (via), cargo, ELF tools (via) | not |
| `validate_once` |  |  |  |  | yes | git | not |
| `verdict_assertion_lint` |  |  |  |  |  | .rs text | wired |
| `verdict_leg_mutation` |  |  |  |  |  | .rs text, git, cargo | not |
| `verdict_reason_lint` |  |  |  |  |  | .rs text | wired |
| `verify_plan` |  |  | yes | JSON |  | cargo | not |
| `witness_boundary_gate` |  |  |  |  |  | .rs text | wired |
| `workflow_cache_budget_gate` |  |  |  | JSON |  | YAML | wired |
| `workflow_cache_save_gate` |  |  |  |  |  | YAML | wired |
| `workflow_preamble_gate` |  |  |  |  |  |  | wired |
| `workspace_exclude_lane_gate` |  | yes | yes | JSON |  | cargo | wired |
| `wz_config` | via gate_reason_claims | via upstream_citation_anchor_gate, nondefault_feature_legs_gate | yes | TOML, JSON, MD (via) | via upstream_citation_anchor_gate, gate_reason_claims | .rs text, git (via), cargo, ELF tools (via) | not |
| `wz_package` | via gate_reason_claims | via upstream_citation_anchor_gate, nondefault_feature_legs_gate | via build_normalization, wz_config, ... | TOML (via), JSON, MD (via) | via upstream_citation_anchor_gate, gate_reason_claims | .rs text (via), git, cargo, ELF tools (via) | not |
| `z8_expectation_gate` |  |  |  |  |  |  | wired |
| `z8_upstream_suite` | via gate_reason_claims | via upstream_citation_anchor_gate, nondefault_feature_legs_gate | via upstream_feature_census, upstream_switch_map, ... | TOML (via), JSON, MD (via) | via upstream_citation_anchor_gate, gate_reason_claims | .rs text, git, cargo, ELF tools (via) | not |
| `zenoh_c_archive_arm` | via gate_reason_claims | yes | via wz_config, upstream_switch_map, ... | TOML (via), JSON (via), MD | yes | .rs text, git, cargo (via), ELF tools (via) | wired |
| `zenoh_c_census_arm_reach` | via gate_reason_claims | yes | via wz_config, upstream_switch_map, ... | TOML (via), JSON (via), MD (via) | via zenoh_c_archive_arm, upstream_citation_anchor_gate, ... | .rs text, git (via), cargo (via), ELF tools (via) | not |
| `zenoh_c_oracle_arms` | via gate_reason_claims | yes | via wz_config, upstream_switch_map, ... | TOML (via), JSON (via), MD (via) | via zenoh_c_archive_arm, upstream_citation_anchor_gate, ... | .rs text (via), git, cargo (via), ELF tools (via) | wired |
| `zenoh_stats_golden` |  |  |  |  |  | cargo | wired |
| `zephyr_board_table_gate` |  | yes |  | JSON, MD | yes |  | wired |
| `zephyr_cargo_lines` |  |  |  | JSON |  | cargo | not |

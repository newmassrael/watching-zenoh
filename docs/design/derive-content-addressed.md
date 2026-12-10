# A derivation is keyed by what it reads, made once in the fleet, and fetches by the commit

Status: design, 2026-12-10, branch `gitlinkfix-1210-derive`. Owner direction of 2026-12-10, given
through the coordinator: the lasting structure, not the cheapest repair. The first step (one
fetch per gitlink commit, no blob fetched alone) landed before this design as its own fix; the
rest is the stages of section 6, each with its failing test first.

## 1. What went wrong

A repository that pins wz asks `dll_lanes.py --pick` which candidate commit to move to. Each
asked commit is derived (`dll_lanes.derive_at`): the commit's tree is unpacked whole from git
(`dll_lanes.unpack`), the running reader is written over its `scripts/lib` (`overlay`), and each
submodule's package graph is placed below it (`gitlinks.place`). On 2026-12-10 one such call ran
44 minutes without ending: `vendor/sce`'s commit was fetched into the user's cache without blobs,
and placing it read thousands of blobs, each fetched alone (24 fetches in 15 seconds). The
first fix (`gitlinks.fetch_commit`, `gitlinks.whole`) fetches the commit whole in one fetch and
never reads a repository that lacks a blob of it. Three defects remain under it:

1. **The key is the whole tree.** A derivation is kept by the commit's tree id and the reader's
   hash (`dll_lanes.derivation`). Nearly every landing moves the tree (a ledger round, a record
   under docs/), so nearly every candidate is derived again, ten minutes on one worker, though
   what the derivation reads did not move.
2. **A derivation is kept by one machine.** The cache is `~/.cache/wz-dll-lanes`; every machine and
   every account derives the same tree again, and the session that asks pays the CPU.
3. **What is fetched is decided by what is read, one read at a time.** The derivation reads a
   whole checkout, so it needs a whole tree on disk and every submodule's files; a fetch decided
   by reads is a fetch per read.

And a fourth, of every tool: a fetch that names a branch (`git fetch origin main`) moves
`refs/remotes/origin/main` of the clone, which every worktree shares. On 2026-12-10 a measurement
(`scripts/size-verdict.sh`) ended without measuring, its fetch losing the lock of that ref to
another worktree's.

## 2. What a derivation reads today

| Reader | How | Where |
|---|---|---|
| The commit's tree as git objects | `GitTree(root, rev)`: the whole path table (`ls-tree -r`), blobs by `cat-file --batch` | `dll_lanes.derive`; `lane_digest.context` and `lanes` (`_read_context`, `_planned`), every lane analysis (`lane_digest.analyse`) |
| The commit's files on disk | `git archive` of the whole tree into a temporary directory; read through `ROOT` | `wz_config.load_decl`, `wz_config.manifest_features`, `pico_windows_package.resolve_build` (profiles, Kconfig, manifests), `cargo metadata` |
| Each submodule at its gitlink | what cargo reads to load the graph (`lane_graph.manifest_inputs`), written below the tree | `gitlinks.place`, `place_graph` |
| The reader | every module of `scripts/lib` beside `dll_lanes.py` (`reader_hash`) | `overlay` |
| Earlier analyses | the clone's plan store, by content (`plan_store.py`, `WZ_PLAN_STORE`) | `lane_digest` |

Nothing states which of the tree's paths the answer depends on; the answer is therefore keyed
by all of them.

## 3. Principles

1. **A derivation declares what it reads and reads nothing else.** The declaration is data of the
   reader (it moves with the reader's hash), not of the commit asked.
2. **The key is the content of what is declared**, computed from git's tree objects without reading
   a blob: two commits whose declared entries hold the same blob ids, and the same reader, have
   one derivation.
3. **What is fetched is decided by the declaration, before anything is read**: the trees of a
   commit, then the blobs of the declared paths, each in one fetch; never a fetch per read.
4. **A key's derivation is made once in the fleet** and read by every machine and account after.
5. **A tool's fetch moves no ref another process reads.** It writes FETCH_HEAD or a ref of its own
   namespace.

## 4. Structure

### 4.1 The declaration

`derive_inputs.py` (new, beside `dll_lanes.py`) holds the declaration of the derivation:

- `CONTENT`: globs of the paths whose bytes the derivation reads (manifests and locks, the lane
  declaration `scripts/lib/lanes.toml`, `.github/workflows/ci.yml`, `scripts/run-ci.sh`, the
  profiles and Kconfig sources, the crate sources the closure reads for test-only modules and
  `include!`, the scripts the lanes run as the analyses read them).
- `PRESENCE`: globs of the paths whose presence alone is read (cargo's target discovery below a
  manifest's directory: `src/bin`, `examples`, `tests`, `benches`, `build.rs`; a file a lane's
  glob lists). Their content is not an input.
- The gitlinks of the tree, by commit id; of each submodule, `CONTENT` and `PRESENCE` as
  `lane_graph.manifest_inputs` and `graph_file` say (graph files by content, the rest by
  presence).

The globs are measured, not guessed: `dll_lanes.py --check` derives HEAD on its projection and on
its whole tree and fails on any difference and on any read outside the declaration (4.3), naming
each. A reader that asks a question whose answer depends on an undeclared path (a glob over
`docs/`) is changed to not ask it, or the path is declared, each case by its cost: a path declared
moves the key whenever it moves.

### 4.2 The projection and the key

For the asked commit, the projection is a commit whose tree holds exactly the declared entries:
each `CONTENT` path with its blob id, each `PRESENCE` path with the empty blob, each gitlink with
its commit. It is made with `git mktree` from the commit's path table (`ls-tree -r`, no blob
read) in a `git_tree.scratch_objects` scope, and committed with `FIXTURE_COMMIT_ENV`, so the
same declared content names the same commit on every machine.

The key is `<projection tree id>-<reader hash>`. It replaces the whole tree id in
`dll_lanes.derivation`; the local cache (`~/.cache/wz-dll-lanes`) stays as the first place a key is
looked for.

### 4.3 Reading only what is declared

- The derivation runs on the projection: `GitTree` and `lane_digest` are given the projection's
  commit, and the disk tree is the projection unpacked, submodules placed (4.4). An undeclared
  path is not there to be read.
- Absence is not refusal, so the projection's tree is read through a guard: `git_tree.GitTree`
  takes the declaration, and `read`, `text`, `glob` and `under` of a path or pattern that can
  reach an undeclared path raise `Undeclared`, naming it. The derivation refuses (exit 2) with the
  path and the reader's frame.
- Disk reads below the unpacked tree go through a Python audit hook (`open`, `os.listdir`,
  `os.scandir`) installed by `--derive`, with the same refusal. A `stat` is not audited by
  CPython; the differential check of `--check` (4.1) is what finds a probe that way.
- In the fleet (4.5) the action runs traced (bx RFC 0105, 4.3 3 and 11.6): a file read outside the
  action's declared inputs refuses the run, whatever reads it.

### 4.4 Submodules: one store, fetched by the declaration

- **One object store per machine**: `~/.cache/wz-gitlinks/store.git`, a bare repository holding
  every submodule commit the machine's clones lack; one remote per URL (named by the URL's hash),
  each fetched commit kept by a ref of its own namespace (`refs/wz-gitlinks/<remote>/<commit>`), so
  nothing prunes it and every later fetch offers it as a `have`: a new pin brings only what moved.
  It is never a partial clone (no promisor remote), so no read of it fetches. A reader of the
  projection reads it through `GIT_ALTERNATE_OBJECT_DIRECTORIES` beside the clone's own objects;
  nothing is copied. The per-path repositories of the first fix are left unread and removed.
- **Fetched by the declaration, in two bounded fetches per commit**: the commit's trees
  (`--filter=blob:none`, negotiated by the store's refs), which give the key and the declared
  paths' blob ids; then, only on a key the caches lack, the `CONTENT` blobs of the submodule in one
  fetch of their ids. `PRESENCE` paths are placed empty: cargo reads that they exist, not what
  they hold. A lazy fetch cannot happen: the store has no promisor, and each read is preceded by
  `whole`-style check of exactly the blobs it reads (`rev-list --missing=print`).
- A clone's own module repository is read first when it holds the commit with the declared
  blobs, as today.

### 4.5 Made once in the fleet

A bx product action (bx RFC 0105) makes a derivation:

```toml
critical = ["actions.*.products", "actions.*.untracked_inputs"]

[[untracked_input]]
name     = "derive-projection"
patterns = [".derive/in/**"]

[actions.dll-derive]
run              = "python3 -I scripts/lib/dll_lanes.py --derive-projection .derive/in --out .derive/out"
inputs           = ["scripts/lib/**"]
untracked_inputs = ["derive-projection"]
products         = [".derive/out/**"]
cache            = true
reproducible     = true
network          = "deny"
```

- The caller computes the key (4.2); a hit in the local cache answers. Else it writes the projection
  (the declared files of the commit, the gitlinks' placed files and the projection's path table)
  below `.derive/in` (ignored by git), runs `bx --action dll-derive`, and keeps the product under
  its key in the local cache. The action's key is the content of `scripts/lib/**` (the reader)
  and of `.derive/in/**` (the projection): the same content as 4.2's key, so one key is one action
  run in the fleet, and the realisation record answers every later caller without running it.
- The action reads no git repository of the caller and has no network: it makes the projection's
  repository from `.derive/in` inside its copy. The plan store is not read there.
- `reproducible = true`: a derivation is a function of its input bytes; bx runs it twice and keeps it
  only when both answers are the same bytes, which also tests that the derivation is deterministic.
- Where bx is not on the machine or the call is inside a run bx placed (`BX_RUN_SLICE`,
  `BX_ACTION`), the derivation runs here on the projection, as the wz-verify product does
  (docs/design/land-submit-side.md section 4: `WZ_TOOL_BUILD`).
- The critical keys match those of `[actions.wz-verify]` (the land-submit lane); the declaration lands
  only once every fleet machine and the integrator run a bx that reads them.

### 4.6 A tool's fetch moves no shared ref

- A fetch of a branch is `git fetch --refmap= <remote> <branch>` read back from FETCH_HEAD, or
  writes `refs/wz/<tool>/...` by an explicit refspec; never the configured refspec. A fetch by
  commit id moves no ref already.
- `fetch_ref_gate.py` reads every `git fetch` of `scripts/`, `.githooks/` and the workflows'
  run steps and fails on one that names a ref without `--refmap=` or with a destination outside
  `refs/wz/`, naming the file and line. Fixed with it: `land.sh`, `size-verdict.sh`,
  `verify-once.sh`, `preflight-shapes.sh`, `postsubmit.sh`.

## 5. What does not change

- The derivation's answer and its schema (`wz-dll-lanes/1`); the `--reds` and `--pick` contracts.
- The reader is the running one, whatever commit is asked.
- `cargo_tree` (the hosted plan's `cargo_loads`) keeps the first fix's whole fetch until stage 3
  moves it onto the store.

## 6. Stages

Each stage is one commit or a few, its failing test first.

1. **Declaration and projection** (`derive_inputs.py`, `git_tree` guard, `dll_lanes` on the
   projection): red first: a selftest fixture whose derivation reads an undeclared file is not
   refused; two commits differing only in an undeclared path derive twice. Then `--check` reports
   the undeclared reads of HEAD and the declaration is measured from it.
2. **Fleet product**: `[actions.dll-derive]`, `--derive-projection`, the caller's flow; red first:
   the action run on a projection gives a different answer from the in-place derivation, or the
   key of the action differs for the same projection.
3. **One store**: `store.git`, negotiated tree fetch, declared-blob fetch; red first: a fixture
   origin counting fetches (`remote.origin.uploadpack`): a second pin of a submodule fetches the
   unchanged trees again, and a placing fetches more than two times.
4. **Fetches move no shared ref**: the gate red on today's scripts, then the five fixes.

## 7. Decisions

- Whether `PRESENCE` paths may be placed empty for every reader of a placed submodule, or only for
  the derivation (`cargo_tree` runs `cargo metadata`, which reads presence alone; a future reader of
  content would need `CONTENT`). Recommended: every reader, with `place` taking the declaration.
- Whether the fleet product replaces the local cache or sits behind it. Recommended: behind it; the
  local cache costs a file read and keeps a machine without bx answering.

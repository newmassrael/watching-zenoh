# Release builds compiled by a recorded profile

Status: steps 1 and 2 of section 9 are built; no record is made yet. Owner decision of 2026-12-26: a release build of the zenoh-pico C library, on
Linux and on Windows, is compiled by a profile recorded from runs of the library. Steps and their state are in
section 9.

## 1. What is decided

- **The profile alone.** The compiler is given the record (`-C profile-use`) and no option beside it. The
  record says how often each branch is taken; the compiler lays the taken path out in a line, inlines where it
  is hot and builds what never ran for size. Splitting a function's cold blocks into bodies of their own
  (`-hot-cold-split`) was measured beside it and is not used: it took at most 1% more off the instruction
  cache's misses and wrote 6 to 8 KB more of unwind tables. Splitting at the machine level exists for ELF
  alone and is not used either, so both platforms are compiled alike.
- **What it gives, on Linux x86-64** over the measured cells: instruction cache misses 25 to 27% fewer,
  instructions 5 to 6% fewer, code 1 to 16 KB more, unwind tables about 30 KB more. Windows is not measured, and
  a Windows release is compiled by a record only once a reading on Windows shows the gain (section 7).
- **What stays as it is.** Every official reading is of a build with no record: the performance matrix, the
  instruction ratchet, the four size images and the size budgets. A landing never waits for a record.

## 2. The record

One record for each library a release ships, by target and by threading arm (the features and limits of a
build, `build_digest`): `deploy/profiles/<target>-<arm>.profdata` beside `<target>-<arm>.json`, its key. The
record is the merged, indexed form `llvm-profdata` writes, of the `llvm-tools` the pinned toolchain carries.

It is kept with the sources, not made at the build: counts depend on how the threads of a run interleaved, so
two recordings differ, and a release that made its own would have bytes no one could make again. Kept, it is
an input like a lock file: the same commit gives the same library (section 5).

It is kept by the workspace that builds the release, beside that workspace's sources. The key's crates and the
hash cargo puts into every name are of the workspace a library is built in, so a repository that builds a release
by a pin of wz makes and keeps its own records, and one of wz's own tree is of the package wz's own entry builds.
What makes a record, the list of scenes, the recorder and the refusal, is wz's and in one place: such a repository
runs them from its pinned checkout, on its own manifest.

A record is of one target. A function's counts are matched by its name and a hash of its control flow, and
cargo puts the target into the hash inside the name, so a record made on Linux names no function of a Windows
library. Windows runs code Linux does not have, besides.

## 3. The key, and what refuses

The key says which library the record is of, by what the compiler read and by nothing else:

| field | what it holds |
|---|---|
| `crates` | for each package of the library's graph with a directory in the tree, a digest of the files the library is compiled from; its generated sources with it |
| `locked` | for each other package, its version and the lock file's checksum |
| `toolchain` | the compiler's release, commit and LLVM version |
| `target` | the triple |
| `build` | the digest of the features, limits and policies (`build_digest`) |
| `configs` | a digest of each cargo configuration the build names, and of the workspace's profile |
| `scenes` | a digest of the list of scenes it was recorded from (section 4) |
| `profdata` | the digest of the record itself |

A commit is no part of it. The record is committed after the sources it is of, so a key that named its commit
could never be that of the commit it lies in; and a landing that touches no file of the library leaves it
standing.

A release build computes the key of what it is about to compile and holds the record's to it before anything
is compiled. A field that differs refuses the build with exit 2, and the refusal names each crate that moved,
came or went, the compiler, the configuration, whatever it is; it ends with the action that records again
(section 6.1). There is no word that ships a stale record. A package compiled by a record carries the record's key
(`record/<name>.json`, an entry of the manifest's `inputs`), and one that carries none was compiled by none: that
is what a build that is not a release is, and what a release is refused for from the first record on.

The compiler's own answer to a stale record is weaker and is not relied on: it warns of a function whose hash
moved, drops its counts, and goes on.

## 4. The scenes it is recorded from

`deploy/profiles/scenes.toml` lists them, and `scripts/host-bench/profile_scene.c` runs one: publish (alone, in
batch windows, with an encoding and an attachment), one publisher to many, an echo out of a callback, get and
answer, declare and undeclare, liveliness, open and close, over TCP and over a multicast group, the two the
measured cells use. They are written for this repository from what the API does.

The list is not the measured cells, and `scripts/lib/profile_scenes.py --check` holds it apart from them. The
performance tables name the payload size of every cell that has one; a scene of any such size is refused by name,
whatever its operation, transport and peers, which is wider than refusing the same cell. The cells of an operation
that carries no payload (a declaration, a token, an open) are of one pair of nodes, so such a scene at one peer is
refused. A reading over the cells is then of scenes the compiler was not shown. Of the gain, 94% stood on cells whose scenes were left out of the record, on one
arm; that reading is made again whenever the scenes change.

A path no scene runs, a refusal most of all, is compiled for size and is slower than before; what it answers
is the same. The record is a weight on branches and never a fact the compiler may assume.

## 5. The same input, the same bytes

The library's bytes are of the commit: the sources, the lock file, the toolchain and the record are all in it.
Three things hold that:

- the record reaches the compiler by a path named by its content, as the layout plan does, so another record
  is another build and the same one is not compiled again;
- the packaging rule maps that path as every path of the build is mapped, and the check of shipped names reads
  the library for it;
- a release is built twice from clean directories and compared, as the DLL is now.

## 6. How a record is made

`capi_library_build.py --record-profile RECORD`, with the words that print the release's build. Two builds:

1. the library compiled as the release compiles it, with `-C profile-generate` in the record's place. Its
   counters need the C runtime to write their file, so on Windows this link takes the C runtime the release
   leaves out; counters are placed before the link, so the counts are those of the release's code. This library
   is never packaged: the check for instrumentation refuses its sections already;
2. each scene run against it, the counts merged, the key written, both files put under `deploy/profiles/`. A scene
   is two processes, the hub and its peers, since a library of one thread answers only while its own program steps
   it. A scene that fails, or a process that left no counts, ends the recording with nothing written: a record is of
   every scene of its list. The scenes run on the host of the library's own target.

### 6.1 Who makes it

The command is what an action of `bx.toml` runs and not what a person types: one declared action for each record,
`library-profile-<target>-<arm>` (the record's name with its underscores as hyphens), beside those of the size
images. A repository that builds releases by a pin declares its own, of its own workspace.

- **What it reads is declared.** Its inputs are the library's sources as the size images' actions name them, the
  list of scenes, the program, the recorder's modules and the toolchain's pin. The record is the action's product,
  kept by the digest of those inputs, so one content is recorded once however many ask. Two recordings of one
  content differ (section 2), so the action says it is not reproducible and the first product stands.
- **It runs where it can.** The action names its tools, its memory and its target's host, and the fleet chooses the
  machine. It measures nothing, so it needs no quiet one.
- **What refuses is still the build.** The action's key is wider than the record's (a file of the tree beside the
  library moves it), so it never says that a record is stale. The release's build does, by the record's own key
  (section 3), and its refusal ends with the name of the action.
- **One lane renews.** The record lane holds each committed key to main once a night, by the check the build makes
  and with nothing compiled. Where one no longer holds, it takes the action's product, and lands the `.profdata`
  and its `.json` under `deploy/profiles/` as an item of their own through the landing queue. Two lanes would write two records of one
  content, so no other lane writes under `deploy/profiles/` but `scenes.toml`, and no landing carries a record
  with its sources.
- **What it does not hold up.** A landing never waits for a record: main may stand with a stale one until the lane's
  item lands, and only a release build asks. A release cut in between is refused, and the answer is the lane's item
  first.
- **When it fails**, the lane is red with the scene's name and the old record stays, stale and refused. A release
  then has no way round but the repair.

The recording is of the toolchain's own instrumentation. Sampled profiles are not used: they need a counter
the measuring hosts do not all lend, and read rare paths as absent.

`core` and `alloc` arrive compiled: what is instantiated from them in our crates is recorded with our crates,
and their own compiled bodies stay as they are, neither recorded nor read as cold.

## 7. Windows

The same record form, key, refusal and scenes. What differs, and has to be shown on Windows before a release
there takes a record:

- the instrumented link (the first of the two builds of section 6);
- the order of the code. With a record the compiler puts functions into `.text$hot` and `.text$unlikely`, and
  the linker orders names within such a group alone. The layout made from a Linux trace is held to the names it
  places (`DLL_HELD_SHARE`); under a record the names are those of the target itself, so the order can come
  from the record (every function with a count), and the Linux trace of a Windows library then goes. Resident
  bytes are read before and after, and the layout that holds fewer is kept;
- control flow guard, exports, imports, names: read from the DLL that ships, as now;
- unwind tables are read by the system and stay. Their growth is read from the DLL.

The reading that turns it on is of the shipped form, x64 and x86, over the Windows cells: instruction cache
misses fewer with no cell's instructions more. Until then a Windows release takes no record, and its manifest
says so.

## 8. What the other judges read

- **ABI and behaviour**: tests of a package run on the packaged library already. They run on the library
  compiled by the record with no change.
- **No panic, stack depth**: read on builds with no record, whose inlining differs. For the shipped library
  the largest frames of the open and the receive paths are read beside those of the build with no record, and a
  growth past the bound is refused.
- **Size**: the images and budgets stay on the build with no record, so a landing's bytes are its own. The
  shipped library's sections are written in its manifest.
- **Microcontroller images** take no record. A record for one is refused by the build.

## 9. Steps

1. The key: computed from the library's graph, written, read, held; each field's refusal named
   (`scripts/lib/library_profile.py`). The build takes a record by an option (`capi_library_build.py
   --profile-record`), refused for any target but a GNU/Linux one. No release uses it yet.
2. The scenes, their check against the cells (`scripts/lib/profile_scenes.py`), the recorder on Linux
   (`capi_library_build.py --record-profile`).
3. Linux, in three parts. What stands with no record: the action of each arm in `bx.toml`; the package entry takes
   a record by a word (`wz_package.py --profile-record`), holds it before it builds, and its package says what it was
   compiled by. Then the first record of each arm, the actions' first products, and the lane that renews them (section
   6.1). Then the switch: a release with no record is refused; two builds compared; the reading over the cells.
4. Windows: the instrumented link, the recorder, the order from the record, the reading. Turned on where it
   gains.
5. The Linux trace a Windows library is laid out by is deleted where the record's order took its place.

## 10. The four conditions, and the step that holds each

| condition | held from | by what |
|---|---|---|
| The record is kept with the sources | step 1 for its form and key, step 3 for the records themselves | `deploy/profiles/<target>-<arm>.profdata` and `.json` are tracked files; the key names the record's own digest, so a record swapped alone is refused |
| A stale record refuses the build | step 1 | the build computes the key of what it is about to compile and holds the record's to it before cargo runs: exit 2, each field and crate that moved by name, and what records again. No option ships a stale one. A release without any record is refused from step 3, on Linux |
| The gain is read on scenes the record was not made from | step 2 for the separation, step 3 for the reading | `deploy/profiles/scenes.toml` is checked against the measured cells and a scene of a cell's size is refused; the reading is over the cells |
| Windows only after its own reading shows a gain | step 4 | until the reading is filed the build refuses a record for a Windows target, and the Windows manifest says it was compiled by none |

The official table is counted as it is now, of builds with no record. What a build with a record reads is written
beside it, in a column of its own that no verdict and no ratchet reads.

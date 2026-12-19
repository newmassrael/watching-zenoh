# The four images read at every landing of main

Status: design and its first implementation, 2026-12-17, on `origin/main` `14e16e0989`, branch
`size-per-landing-1217`. Nothing here was built or measured by this note: the lane's first runs on
main give its first readings and its time.

## 1. The problem

Whether a landing is a structural win is read from the four images a landing is judged by: `nostd`
(`pico-client-coop-nostd`), `pdef` (`pico-default`), `api` (`pico-api-coop-nostd`) and `ship`
(the DLL of the pico C ABI, `host-peer-admin` for x64 Windows), each by its flash and its static RAM
(`scripts/lib/size_verdict.py`, "What is judged"). Today that reading of a landed change is made by
hand: the coordinator picks a base and a head and runs `scripts/size-verdict.sh --base B --head H`
as a job of its own. Three things go wrong with it:

- the base is chosen by a person, and a wrong one judges another change's bytes as this one's (a
  base picked across two landings read +8 KB that the landing did not add);
- the reading comes after the landing, when someone remembers it, so the record of what each step
  of a structural replacement measured (`deploy/size-steps/register/<id>.toml`, `measured`) lags
  the landings it describes;
- `size-verdict.sh` takes each image as a bx product laid on this machine, and reading a product
  made on a remote site fails (bx defect 626), so the reading does not run at all.

What a landing is, is not in question: the landing queue merges one item at a time
(`window_max = 1`), so a step along main's first parents is one landing, and its first parent is
main as it was just before. The right base of a landing is its first parent, and it is a fact of the
history, not a choice.

## 2. What exists

- **The postsubmit tier** (`scripts/postsubmit.sh`, `scripts/lib/postsubmit.py`) judges each new tip
  of main once, every lane by its digest, with each lane's receipt and kept log in the clone's
  store (`gate_ledger.py`). A lane whose digest holds a pass is inherited, so a landing that does not
  move a lane's inputs costs that lane nothing.
- **A reading in a log** (`docs/design/twin-reading-per-landing.md`): Layer C1tw prints the API twin's
  reading on one line of its log, and the sheriff takes it back with `bx --checks ci --show-passing`,
  which hands back a kept pass's log and runs nothing. No artifact channel is needed, so nothing of
  defect 626 is on that path.
- **The image builds**: `scripts/lib/size_image.py` holds the program that builds a case of the cost
  gate (`IMAGE_PROGRAM`, `capability_cost_gate.build`, the build Layer C1cs and C1tw make) and the one
  that links the release DLL (`ship_image.py`, the link of Layer C1pd); `size_verdict.Receipt` reads
  what they print into parts, flash, RAM, symbols and the fingerprint of the tools that built it.
- **The register's landed rows** (`deploy/size-steps/landed.toml`): the landing's derive `size-file`
  writes a row per step an item lands, named by the Change-Id of the change that carries it.

## 3. The design

### 3.1 The lane `C1ls`: the four images of one tree

A dispatch line of `scripts/run-ci.sh`, `layer_c1ls_landing_sizes`, with the kconfig leg C1tw has and
one leg:

    python3 scripts/lib/landing_size.py read

`read` builds each image in the checkout by the program the size verdict's product builds it with
(`size_image.image_argv`, the one place each image's build is named; no second build path), reads
its receipt with `size_verdict.Receipt`, and prints per image one summary line

    landing-size: nostd flash 151234 ram 812 text 140000 rodata ... fingerprint 3f0c...

and the whole receipt, compressed, in lines of at most 3,000 characters
(`landing-size-receipt: <image> <i>/<n> <base64>`), so a log alone carries every section, symbol and
fingerprint line a comparison needs. `ship` is read only where the toolchain holds the standard
library of `x86_64-pc-windows-msvc` (`rust-toolchain.toml` lists it, so every machine provisioned
from the pin does); elsewhere the lane prints `landing-size-unmeasured: ship <why>` and invents no
number. An image whose build or receipt fails is a red of the lane: a landing that breaks an image is
a defect, and its size is not known.

The entry in `scripts/lib/lanes.toml`: `class = "E"` (the images' bytes are linked with the machine's
C start files and linker driver, and the DLL's profile is resolved with kconfiglib, which the key does
not hold, as for C1pd), `tier = "postsubmit"`, `cadence = "change"`,
`packages = [".:wz-capi-pico-lib"]` and the DLL's profile and cargo configuration as `decl`. Every
lane is a step of a hosted workflow (`unwired_lane_lint.py`); it is the one lane of ci.yml's job
`landing-size`, on the night's run as `capability-cost` is. Not a step of that job: each of its two
shards runs near its 1,200 s budget, and four release builds more would take a shard past it. The
job has no apt step and does not run in the build image, as `pico-client-only`: the cases' graph
reaches no `bindgen`, `cmake` or `pkg-config`; the readings a landing record keeps are the fleet's,
and a reading names its tools in its fingerprint.

### 3.2 A reading per tree, a delta per landing

The lane reads one tree; the delta of a landing is composed from two readings, the landing's and its
first parent's. Not a lane that builds both: a verdict of two trees is no function of one tree's
digest (`twin-reading-per-landing.md`, 3.2), while a reading of one tree is, so a landing that does
not move the lane's inputs has the same digest as its parent, the same kept reading, and a delta of
zero with no build at all. Only a landing that moves what an image is built from builds anything.

### 3.3 Every landing, in the postsubmit tier

After a tip is judged, `postsubmit.sh` runs `keep_sizes` in every clone (it writes nothing in the
tree):

1. `landing_size.py plan` walks main's first parents back from the tip to the newest landing that
   has a size record, at most `DEPTH` (8) landings, and stops at a commit whose tree does not declare
   the lane. For each commit it needs it computes the lane's digest (`postsubmit.LaneReader`); commits
   of one digest are read once. It says per digest whether the store holds a pass (`show`: bx hands
   back the kept log) or not (`run`: the lane runs there, recorded as a receipt of mode `reading`).
2. The script checks out each such commit (with its submodules, as the culprit search does) and asks
   bx for the lane's log there.
3. `landing_size.py record` reads the receipts out of the logs and writes, per landing, one record:

       <store>/postsubmit/<landing>/size/<sha256>.json

   beside the tip's record (`postsubmit.tips_dir`), content-addressed as the tip records are. It
   holds, per image, the flash and RAM of the parent and the landing, each part's move, the symbols
   that grew and shrank most, and its state: `measured`, `unmeasured` (no reading on one side, with
   why) or `incomparable` (the two receipts' fingerprints differ: `size_verdict.unlike`'s lines, never
   a number). It prints the same as a table.

`landing_size.py show --landing <commit>` prints the record of any landing again. The coordinator
reads a landing's kind (diet, structural replacement, defect fix, release feature) from its report
and applies that kind's rule to these numbers; the lane judges nothing, it measures.

### 3.4 Machines

A pair whose receipts were built by different tools is `incomparable`, as in `size-verdict.sh`. The
lane does not ask the pinned C compiler (`pinned_cc.py`): the hosted job that runs it has none, and
C1cs and C1tw build the same cases with the machine's. bx binds a run to the toolchain fingerprint most
of the fleet holds when the call names none (bx RFC 0078, 4.10), which makes the two sides of a
landing comparable in the common case; when they are not, the record says so and names the lines.

### 3.5 The register: from the landing to its steps

A record names, from the history alone:

- the Change-Ids of the commits the landing brought (`git rev-list <parent>..<landing>`);
- the steps it filed: the rows of `deploy/size-steps/landed.toml` at the landing that its parent does
  not have, which the landing's derive wrote for this item;
- the steps whose `change` is one of those Change-Ids but that no landed row files.

The record is the measurement of those steps, and no step file copies it: a copy drifts from what
it copies. `size_register_gate.py --measured` reads each landed step's measurement from the record
whose Change-Ids hold the step's `change` (`landing_size.records_by_change`), and refuses a step
file that states a `measured` its record also gives. A step file states `measured` only for a step
that landed before the records. `--check` does not ask a landed step for its record: `--check` is
a function of the tree, and the record arrives after the landing, in the clone whose store keeps
it; `--measured` says which landed steps it has not read yet. The view
(`docs/size/README.md`) shows `record` in the image columns of a landed step that states none.

### 3.6 What it replaces

- The coordinator's hand reading of a landed change (`size-verdict.sh --base <parent> --head
  <landing>`) is the record. `--head` existed for that alone and is deleted, and with it `--base`:
  a base is the merge base a command computes (author) or the first parent (landing), never one
  named by hand.
- `size-verdict.sh` stays as the author's reading of a tip against its merge base before landing
  (D2): a diet step is held to "no image grows" at each step before it lands, which a record of the
  landing cannot give. It needs a product laid here and so waits on defect 626; nothing in this
  design depends on it.
- The hand-written `measured` of a landed step: the record is its measurement (3.5).

## 4. Decisions

Decided by the coordinator on 2026-12-17:

- **D1, the register reads the record.** Neither a sheriff that commits the `measured` line nor a
  person: the landing record is the one place a landed step's measurement is, and the register reads
  it by the step's `change` (3.5). The hand `measured` stays on the steps that landed before the
  records.
- **D2, `size-verdict.sh` stays**, for the author's reading before landing against the merge base a
  command computes (3.6).
- **D3, deferred.** A landing that turns a capability of the release profile on: the record gives the
  whole DLL's move and names the capabilities that changed, which is enough for now; the split into
  the common capabilities' DLL and the value of the new one (`size_verdict.py`, "A capability turned
  on") is not made here.

## 5. Steps

| step | change | files |
|---|---|---|
| S1 | `image_argv`, the one place an image's build is named | `scripts/lib/size_image.py` |
| S2 | `landing_size.py`: `read`, `plan`, `record`, `show`, `--selftest` | `scripts/lib/landing_size.py`, `scripts/lib/tool_budgets.toml` |
| S3 | the lane `C1ls`, in ci.yml's job `landing-size` | `scripts/run-ci.sh`, `scripts/lib/lanes.toml`, `.github/workflows/ci.yml`, `.github/cache-classes.json` |
| S4 | `keep_sizes` and the record mode `reading` | `scripts/postsubmit.sh`, `scripts/lib/postsubmit.py` |
| S5 | `--head` and `--base` deleted | `scripts/size-verdict.sh`, `scripts/lib/size_verdict.py` (its selftest) |
| S6 | the register reads a landed step's measurement from its record (D1) | `scripts/lib/size_register_gate.py`, `scripts/lib/landing_size.py` |

## 6. What this note does not claim

- How long `C1ls` takes: four release builds where nothing was built before, fewer after C1cs on one
  machine. Its first postsubmit runs measure it, and the first hosted run of `landing-size` sets its
  budget; its 30 minutes are a ceiling until then.
- That two fleet machines always read one tree alike: the fingerprint says when they did not, and the
  record then holds no number.

# The submit side of a landing does only what is cheap and decided by the item

Status: reference, 2026-12-20.

Owner direction of 2026-12-10: a
landing must not spend the session machine's memory or CPU when the fleet has a machine for
the work; cost is not the measure, the lasting structure is.

## 1. What the submit side runs today

`scripts/land.sh` at c7ecf01f9a, in order, on the machine of the session that lands:

| # | Step | What runs here | Cost | Done again by the integrator |
|---|---|---|---|---|
| 1 | dirty tree refused, `git fetch origin main` | git | seconds | no |
| 2 | `land_preflight.py --check` | `bx --land-queue --json`; git's merges of the item onto main's tip and the open items ahead, in scratch objects; the pre-push hook's gates and `TIP_GATES` on the first of them, in a checkout of it (section 8) | seconds; 41.6 s for an item of 10 merges, 5 of them with generated files to derive, at its first reading (32 CPUs, load 9 to 20, 2026-12-13); reads git objects, builds nothing | the integrator makes the merge itself and its pre-push hook judges gate 0m: the preflight predicts what the integrator decides |
| 3 | `round_descriptor.py write` | reads the four prose files, writes the TOML, reads it back | under a second | the derive `file-round` reads it (`append --first`) |
| 4 | `file-round.sh --check` | `round_descriptor.py append --check`, which runs `append-round.sh --check-only` once: `mnemosyne-cli query --list-sections` (0.29 s, 77 MB resident, measured on this tree), the home-path scan of the prose, and three gates of tools/wz-verify through `scripts/wz-verify.sh`: `upstream_citation_anchor_gate --prose`, `tree_citation_gate --prose`, `round_prose_shape --bullets` | the first gate builds tools/wz-verify in release into the worktree's own target directory, cold in a new worktree; on 2026-12-10 that rustc was killed for memory and the landing refused. The upstream gate reads the pinned upstream checkout where the machine has one | yes, all of it: the derive `file-round` runs `append-round.sh` on the candidate with the same impact resolution and the same gates before it appends |
| 5 | `git commit` of the descriptor | pre-commit: schema pin, identity, the home-path delta of the staged blob, removed-module callers, `runci_plan.py --check --tree ':'` (passes untouched with no plan input staged), and `validate_once.py`; commit-msg | the new file changes the checkout, so `validate_once` misses its key and runs `mnemosyne-cli validate-workspace` (19-69 s, its docstring) | the pre-push hook's SSOT gate validates the candidate |
| 6 | `bx --land` | submits and waits | nothing runs here | - |
| 7 | `git fetch`, reset or rebase onto origin/main | git | seconds | - |

Step 4 is a whole second judgment of the round on the wrong tree (the author's HEAD, not the
candidate), and the only step that compiles. Step 5's validation judges the author's tree, which
the integrator judges again as the candidate.

## 2. Where a judgment belongs

A judgment runs where its inputs are, once.

- Decided by the item alone: the descriptor's form (its five keys, non-empty prose, that it reads
  back as written), the grammar of its impact ids (a list of ids, none holding a comma or white
  space; a section id is resolved only against a store), the author's own home directory in the
  staged text (the author's `$HOME` exists only on the author's machine; pre-commit Check 6). These
  run on the submit side; they read nothing but the item and cost milliseconds.
- Decided by the candidate: whether an impact id names a section of the store the item lands on,
  whether a citation of this tree names a line it has, whether an upstream citation resolves at the
  pin, the prose shape the ledger freezes, and the store's validation. Their inputs are the merged
  tree, the store at main's tip and the pinned upstream. They run once, on the integrator, in the
  derive `file-round` and the pre-push hook, which already run every one of them.
- A prediction of the integrator's git merge (step 2) stays: it reads git objects for seconds and
  builds nothing, and it says a conflict before the item waits its turn. It is not a second
  judgment: the integrator's merge is the act, the preflight reads what that act will meet.

## 3. The submit side after this design

Every step of section 1. Step 3 also refuses an impact id with white space in it (no section
id of the store holds any; such an id is a phrase, not an id).

Step 4 was taken out of `land.sh` on 2026-12-10, for the tool it built on the session's machine and
because the integrator judges the same round again, and it is back. Items are judged many at a time
now, and a derive that fails on one item's round ends the turn of all: on 2026-12-24 a hard-wrapped
bullet of one item failed a turn of 25. The build is gone too: bx makes a gate binary the machine has not
kept (section 4). `land.sh` runs `file-round.sh --check` with no file, so the round being submitted and every
descriptor the commit already carries are asked by the script that files them, and there is no
second list of the checks. The step that must not be made twice is a build; this one reads prose for
seconds.

The integrator's verdict, on the tree the round is filed on, still decides: a section or a cited
line that main removed since is returned there (`derive-failed`, the derive's own words).

The filing asks once for the whole landing. A candidate of n items carries n descriptors, and until
2026-12-24 each was judged and appended by its own run of `append-round.sh`: the store's sections,
the upstream checkout, this tree's files and the gate binary were read n times. The chain the filing
stands in took 16.8 s with one round, 30.7 s with 4, 74.6 s with 10 and 122.7 to 141.9 s with 20
(the integrator's logs of that day). Now `round_descriptor.py append` gives every descriptor to one
run of `append-round.sh`, which asks each question once of all the prose and then appends each
round; what is left of a round's own cost is one append. The run says what each part took
(`append-round: took: ...`).

One refused descriptor files none, and does not hide the next: every question is asked, and the run
ends with one line for each refusal, `<descriptor>:<line> (<key> line <n>): <why>`. They stand last
because the queue shows an item's author the last lines of the action that failed (bx RFC 0024,
4.5g). Which item goes back is bx's to find: today by judging shorter prefixes of the queue, and with bx RFC
0134, 4.3 by running this one action over fewer of the items that change what it reads. Both need the
answer for a round not to depend on the others beside it, and it does not: the questions are
asked of each prose file by itself. An inventory edit does depend on those filed before it, below: it
is the later file that is refused, by its own path, and the shorter prefix without it is filed. The path that begins each line is one item's, the one that added
the descriptor, so an integrator that read it would need no second run.

**A change of the store's inventory is carried the same way.** No commit of an item writes the store, and
a lane's change can make an entry untrue (the debt it repays, a line an entry cites that it deletes) or owe
a new one. The lane commits the change as `docs/rounds/pending/<slug>.inventory.toml`, whose form
`scripts/lib/inventory_edits.py` states, and the filing applies it after the rounds with the store's
`set-inventory-status` and `add-inventory-entry`. The frozen ledger is not touched: it holds the rounds, and
an entry of the inventory may change as often as it is wrong.

| two items change | what the filing does |
|---|---|
| different parts of one entry's reason | applies both |
| the same part | applies the first; the second no longer finds its `reason_old` and is refused |
| one status, or one new id | applies the first; the second is refused by its `status_old`, or since the id is there |

An edit names a part of the reason that stands there once, and not a whole new reason, because a whole one
would write over what the item before it said. Everything is judged before the first write, and where the
store does not take what was judged, a round or an edit, its files are put back. `land.sh` asks the same
before it submits, and `reason_citation_gate.py` with it, which reads the reasons as the filing will leave
them, on the lane's own tree too. The other gates that read a reason (its grade, the lanes it names, its
upstream citations) read the store as it is until the filing: a landing is judged after it, so they judge the
new text there, and a change of an atom's grade can look inconsistent to them on the branch before.

## 4. Tool binaries are made once for their sources

`scripts/wz-verify.sh` built tools/wz-verify into each checkout's target directory, so every new
worktree compiled it again, cold. The binary is a function of its sources, the toolchain file, the
cargo configuration, the flags cargo reads and the C library it links, so it is kept by those:

- the store is on by default: `WZ_VERIFY_STORE`, else `$XDG_CACHE_HOME/wz-verify-store`, else
  `~/.cache/wz-verify-store` (the host's, as `validate_once.py` keeps its passes). Every checkout
  of the host whose inputs hold the same content runs the same binary;
- the key is the content of the inputs as the checkout holds them, staged into a scratch index, so
  a checkout with changes of its own has a key too and is built once for that content, not once per
  call; the machine's C library is a part of the key;
- what is keyed is what is built: a call takes the inputs out of the checkout once, and the key and the
  build are of that copy (bx is given a commit of it), wherever the checkout moves while the build
  waits. On 2026-12-24 a checkout that lands one item after another left a binary of the next item under
  the key of the one before, and every tip of those sources was judged by it;
- a binary says the digest of the sources it was built from, and one that does not say the key's is
  neither kept nor run;
- the copy is built in a directory of its own (`target/of-sources`), never in the checkout's. Cargo names a
  package by its place under its workspace and judges a library by the times of the files it was built from,
  so in one directory a `cargo test --release` of the checkout took the copy's library for its own, and from
  2026-12-24 06:35 tested the sources of another commit, red or passed;
- one key is made once at a time: a lock of the key, and a second caller waits for the first. An
  entry is written under a name of its writer's own and renamed in, so no caller reads half of one;
- the slots of a build machine share the store (`[view] shared` in bx.toml), so a run in a fresh
  slot finds the binary another slot built;
- keeping an entry prunes the store: the 32 entries used last stay, of those only what was used in
  the last seven days, and past the 32 what was used within the hour.

Making a missing entry is a placement, so it is bx's (owner rule: heavy builds go to bx):
`[actions.wz-verify]` in bx.toml is a product action (bx RFC 0105), keyed by the same inputs, whose
product is the binary at `products/wz-verify`; `bx --product wz-verify --at <commit>` makes it
once in the fleet, and `wz-verify.sh` keeps it in the store under its key. `WZ_TOOL_BUILD` says how a missing entry is made: `bx` or `local`, or `none`, by which
nothing is made and the call ends in 2 (not judged); unset, it is `bx` where bx is on the machine and the call is not inside a run bx placed (`BX_RUN_SLICE`) or the
action itself (`BX_ACTION`), else `local` (a hosted runner, a fleet run, the action). A product
that does not run here (another C library) is refused by name, never run. The declaration needs
`critical = ["actions.*.products"]` (RFC 0105, 4.15), so its commit lands only once every machine
of the fleet and the integrator run a bx that reads it.

A derive that runs a gate names the product among its inputs (`[actions.file-round]`), and bx makes it once
for the candidate, beside the other derives, and lays it in the run's copy (bx RFC 0105, 32). Before, a filing
on a machine whose store lacked it compiled it, alone and on the way of every item of the batch.

The filing asks three questions, of the files of a round alone, and they are a crate and a binary of their own:
`wz-round-prose` (`[actions.wz-round-prose]`), over the reader `wz-corpus` and nothing of the other gates, whose
three gates grade by its functions too. Of the 190 filings of one day (2026-12-25) the gates binary had 39 keys,
and the three rules with their reader 13 at most, so a filing waits for a build a third as often, and for a
smaller one. The integrator's hook and the preflight ask gates that are not among the three, and wait for the
gates binary where its key is new.

The check of a round before it is submitted (step 4) waits for no build either: where the item's own binary
is not kept, main's answers (`WZ_VERIFY_AS_OF`), here or at the site. It is a prediction, as the step is: the
filing judges the round with the candidate's own. A refusal by main's rules is not taken for the item's; its own
binary is then made and asked.

A call that waits for a binary holds the lock of its key alone. What makes it runs in a process group that ends
with the call and never has the lock: a call that was killed left subshells that held it until their build ended,
and every other call of the key waited (2026-12-24).

The preflight (section 8) runs the gates of the hook and those the commit hook asks, and waits for a binary they
lack. Only an item that changes tools/wz-verify, or the first one after such a landing, lacks it.

## 5. Each local step holds a memory budget

The steps left on the submit side are python tools of scripts/lib and git. Each takes a row of
the budget table of the tool-memory lane (`scripts/lib/tool_budgets.toml`,
docs/design/tool-memory-budgets.md) when that table lands: `land_preflight.py --check`,
`round_descriptor.py write`, `opcount_lowered.py --pend`, `test_sets.py --carry`, `land_flow_stats.py submit`, `where = "local"`, each measured on its
selftest. This design adds no row before the table exists.

## 6. Measured before and after

`land.sh` records each submit-side step it runs, its seconds and its exit status, as one JSON line
to `<git common dir>/wz-land-steps.jsonl` (every worktree of a clone writes the one file):
`fetch`, `preflight`, `descriptor`, `readings` (what main's lanes read of the instructions per operation below
their rows, carried in the descriptor's commit: docs/pico-perf-matrix.md section 3.3), `tests` (the tests main's
hosted runs ran that its records lack, carried there too: `scripts/lib/test_sets.py`, `--carry`), `descriptor-commit` (its
hooks), `submit` (the handover), `wait` (the queue's time, section 7) and `settle`. A submission prints its own steps' seconds in one line, and the
preflight the seconds of each of its parts. `land_flow_stats.py submit` prints each step's count, p50,
p90 and max per window (`--split`), and the submit side's own time without the queue's wait. The
recording lands before the change of step 4, so the windows on either side of that landing are
the comparison.

## 7. Submitting and waiting are two requests

Until this section `land.sh` submitted an item and then waited for its end, about six to seven
minutes an item measured on 2026-12-10. A session that lands several lanes therefore held one
item in the queue at a time: the queue's depth was one, and the integrator's ability to judge
independent items side by side (bx RFC 0083) and to stack conflicting ones in order (RFC 0024)
was never used. Waiting is an observation of the item's end, not part of handing it over, and the
integrator judges the item the same whether anyone waits. So the two are separate requests, as
`bx --land --submit` and `bx --land-wait` already are:

- `bash scripts/land.sh --commit <sha> [--ledger-only] [--land-after <item>]... [-- <append-round
  arguments>]` runs the steps of section 3 (section 8 says what `--commit` and `--ledger-only` are), hands the item over (`bx --land <commit> --submit`), prints `LAND_ITEM=<id>` on
  its own line and ends. It is the default because the default has to leave the queue deep: a
  session that submits and returns at once is the only way more than one of its items is open.
- `bash scripts/land.sh --wait <item>` waits for the item's end (`bx --land-wait`) and, once it
  landed, moves this worktree's branch onto `origin/main` as step 5 did. Who waits and who
  submits may differ, and a branch may carry an item that has not ended yet: the branch is moved
  only when this worktree submitted the item (kept in `<git dir>/wz-land-submitted`, one line
  per item: id, number or `-` where bx gave none yet, commit), the branch still carries its commit, and it carries no other
  item this worktree submitted that has not reached `origin/main`. Otherwise it says why it did
  not move the branch, and `git rebase origin/main` by hand takes up from there.

Exit codes are split the same way. Submitting: 0 submitted (or nothing to land), 1 a step
refused before anything was submitted (the commit named is not HEAD, the preflight, the
descriptor), 2 usage, a dirty tree or no bx, 3 the queue did not take the item. Waiting: 0 landed, 1 returned, 3 cancelled, not in the
queue or its end not known, 4 landed and the branch was not moved because that conflicted or the
tree had uncommitted changes, 5 a form does not compile at the queue's tip since this item, which is still
in the queue, 2 usage.

A branch whose item is still open may be submitted again with more commits. The second item
carries the first one's commits, so their reach overlaps and the queue lands them in its order;
the first one's round descriptor is carried by both, and git keeps its deletion when the first
lands before the second. A new round on such a branch is therefore allowed when every descriptor
already in its tree is carried, the same blob at the same path, by an item the queue holds open.
A descriptor no open item carries is the round of an item that was returned or never submitted,
and arguments after `--` would file a second round for the same work; `bash scripts/land.sh --commit <sha>`
with no round lands it again, as before. A call that does write a round names such a descriptor in it
(`land_preflight.py --ahead`, `rounds_left`; `leaves`, `round_descriptor.py`), and says its name: the branch
gained commits since the item came back, so the author tells the whole of it anew. The filing deletes what is
named and files none of it. The item deletes nothing: until 2026-12-25 its commit did, git paired the round it
deleted with the one it added as a rename, and of the open items whose branches held the first the ones after it
conflicted, four that day. No merge driver helps, since git asks none where a deletion meets a rename.
Refused instead, as it was before, each came back to its author to be taken out by hand: on 2026-12-24 two
submissions of 21. What is left out is what the queue's record says, never what a file looks like. A descriptor the merge base with
main holds came with an item that landed and is not asked about. One whose path an open item holds in another
text stays and the preflight refuses it (`--check --new-round`), since this branch may hold that item's
commit, and left out here the round would be gone from what that item lands. Where the commit of an
open item cannot be read, or an item ended between the two reads of the queue, the refusal stands too.

**The queue's tip is compiled while the items wait** (`scripts/lib/queue_forms.py`). Two items that merge
without a conflict may not compile together: on 2026-12-24 one item had taken away a method another
called, one added an import main had gained at another line of the same file, and two had added one dependency to
a manifest. The integrator finds that of a default form when the second item's turn comes (gate 1p), and of any
other form once main is red with it.
So `land.sh` starts, once the item is submitted and apart from the call, a compile of the first forms
the change asks for, at the commit that holds main and every open item. One runs at a time in a
clone and one waits for it, so many submissions close together are one compile, of what is new since
the last. A red is narrowed to the item it starts failing at and is told, never acted on: the item stays
in the queue. `--wait` ends with it once, in 5, and `--status` shows it. The verdicts are a file of the
clone, so a wait reads nothing more of the remote. The third of the three needs no compiler, and the
preflight returns it: a merge that leaves a manifest cargo does not read is a conflict.

The steps' records (section 6) keep `submit` as the handover alone and `wait` as the queue's
time, so the time on this machine is every step but `wait`.

## 8. The caller names what is submitted, and an item has something of its own

On 2026-12-11 a script whose `git checkout` had failed called `land.sh` in the folder it was still
in, four times. HEAD there was the commit of an item already in the queue. `land.sh` submits what
HEAD is, so each call wrote another lane's round on that commit and submitted the two as a new
item (1548 to 1551, each cancelled). Nothing was wrong with the folder, the round or the commit
taken one at a time: what was wrong was that they did not belong together, and no step asked. Two
refusals ask, each of what the other cannot see.

**The commit is named** (`--commit <sha>`). What to submit was an implicit argument, the state of a
folder, which a caller can be wrong about and a program cannot check. It is an explicit one now:
a submitting call that names no commit is refused, as is one whose commit is not HEAD, with both
commits and the branch said. HEAD stays the thing submitted, since the round's descriptor is
committed on it, so the name is a compare-and-set: the folder must be where the caller believes.
A name that follows HEAD (`HEAD`, a branch) is refused, because it agrees with any folder. HEAD is
compared again before the descriptor is written and after it is committed, so a folder another
process moves meanwhile submits nothing. A caller that writes `--commit "$(git rev-parse HEAD)"`
has checked nothing, and no program can tell; a script keeps the sha when it makes the commit. By
hand, the refusal says the folder's branch, commit and subject and the line that lands it.

**The item has something of its own** (`land_preflight.py --check`). The preflight already stacks
the open items that change a path of the item on main, in the queue's order, and merges the item
onto the last tip. What the item's merge changes of a tip, round descriptors aside, is what is left
of it there; nothing left on the last tip means main and the items ahead make all of it, and the item is refused, each item named
that carries its commit or makes its changes. It is read from trees, not from commit ids, so the
same change in another commit is found too. The commit of a returned item is in no open item, so
it lands again; a branch that gained a commit since its open item has that commit left.

A round of the ledger alone is the one landing with nothing of its own, and says so:
`--ledger-only`. It holds the other way as well: such an item may change nothing of main but round
descriptors, so the flag does not let a round land on another item's commit.

An open queue the preflight could not read leaves the second question unanswered, so the call is
refused (it could not have been submitted either: the same queue takes the item). An open item
whose commit the clone could not fetch is named and not judged, since an item that landed between
the two reads is such an item.

**The hook's gates are asked of the merge the integrator would make** (`candidate`, `hook_gates`). The queue
judges one candidate at a time, so a candidate the pre-push hook refuses costs every item behind it. The
preflight makes git's merge of the item onto main's tip, as the integrator does and by the merge drivers main
holds, in a checkout of its own that goes with the call, and runs the hook's gates there against main's tip,
side by side. Which gates is read off the hook of that merge: each `# ─── gate` section is asked by itself, on
the ref line the landing pushes, unless a line under its `grades:` says why not (`# preflight: no -- <why>`:
0q and 0p judge the push and not the item, 1b and 1d what the filing writes on the candidate, 1p compiles). So a
gate added to the hook is asked at the submission with no second list to write it in, and the selftest holds
that each section is asked, sets up what the others read, or says why it is neither.

What the item changes is the merge against main's tip, never a range from a commit of its history. An item that
carries another has more than one merge base with main once that other landed by a merge of its own, and a range
from either holds what the other side brought: on 2026-12-24 two items were refused for rows they had not
touched. An item older than main read, the other way, what main gained since as what it removed. The merge has
one such base, main's tip, whatever way the item came.

Until 2026-12-24 the preflight held a list of eight gates of its own, each run on the item's commit, in the
folder where the gate read a whole tree. The hook had gained gates since that the list lacked (0, 0b, 0b2, 0c,
0d, 0t, 0s, 0w, 1, 1i, 1m and 2), and an item was returned for one of them after its wait.

Gate `arms`, the selftests of the gate modules and shell scripts an item changes, and the others of `TIP_GATES`
are no gates of the hook, so nothing asks them again before the landing. They are asked of the same merge, and
what the arms ran is said with its seconds.

**No answer is no pass.** A gate that could not judge the item, a merge that was not made or a size register
that was not read is said as `NOT JUDGED`, and nothing is submitted. Each was a line beside a pass before: two
items of 2026-12-24 were submitted unasked by the gates of tools/wz-verify, whose binary was not kept, and the
hook refused both; the size register was given fifteen seconds and spent them in almost every submission, on a
git call for each of its rows (`size_register_gate.Git.history` reads the history once now). A binary that is not
kept is made, and its gates wait for it: bx is asked from the submitting clone (`WZ_VERIFY_ASK_IN`), which is given
the merge's commit for it. Who waits is the next paragraphs' process, never the call that submits.

**The gates' binary is made before the item is judged by it** (`--later`, `land_making.py --judge`). An item that changes
tools/wz-verify is judged by a binary of sources nobody had before: the merge of its change and main's. Of 1,389 submissions
read on 2026-12-26, 51 waited 90 seconds or more for that build, 48 of them such items, and seven ended at `ENDS_SECS`
unjudged and unsubmitted. The call that submits asks once whether the binary is at hand (`wz-verify.sh --at-hand`: kept here,
or placed by bx, never built). Where it is not, the gates that need none are asked in the call, and a refusal of theirs ends
it there. Else the commit is handed to the process below, which makes the binary, asks everything of the commit on the
same tip of main, and submits what that takes. No gate is passed over: what was not asked in the call is asked there.
It is judged once. A main that moved meanwhile is the integrator's to judge, so a busy main cannot keep an item from the queue.
`--tip` has the binary made in the same way, ends NOT JUDGED, and is answered when it is asked again.

**An item's generated code is made before it is submitted** (`previewed`, `scripts/lib/land_making.py`). The integrator
derives out/** and the transport chart's modules of its candidate. Three places can wait for a result nobody has made:

| who waits | what it holds |
|---|---|
| the integrator, in the item's turn | every item behind it |
| the call that submits | every submission behind it |
| a process of the item's own | nothing |

It was the second until 2026-12-26: one submission of that day took 902 s, 845.7 of them in this step. It is the
third now. A result somebody made already is still an answer within the call.

- **The lane begins it.** `--tip` starts the making of a commit it has nothing against, and does not wait. So by the time the
  commit is submitted, its result is kept or on its way. A round added beside the sources moves nothing the generator
  reads, so it is the same result; two makings of one key run one after the other, and the second takes what the first kept.
- **The submission hands the item on.** Once nothing else refuses the item, `land.sh` commits its round, starts the making and
  waits for `SEAT_SECS`. Past them it prints `LAND_MAKING=<commit>` and ends.
- **The making submits the item.** The landing's actions that read the item run on its merge with main, as bx runs them for
  the integrator, which takes the results bx keeps. On 0 the same process submits the
  item, so nobody has to notice that it is done and submit it again. On 1, what the queue would return it for, and on
  2, no answer, it does not; `--status` shows both with their words for a day, and `--wait <commit>` ends with them.
- **It is not lost.** The making's record is on the disk before the call ends. One whose process was killed, or whose machine
  was turned off, stays in `--status` with the call that goes on with it, until the commit is submitted again, cancelled or in
  main. What was made of it is kept by its content, so going on makes none of it again.
- **It can be taken back.** What is being made is no item yet, so `bx --land-cancel` has nothing to name.
  `land.sh --cancel <commit>` keeps it from being submitted. The cancel and the submission are decided under one lock, so
  a cancel that says so is never followed by the item, and a later one names the item to cancel in the queue. The derive
  runs on: a round written again changes nothing it reads, and the next submission takes its result.

The gates that answered in the call are not asked again when a generator's making ends: main may have moved, as it may under
an item that waits in the queue, and the integrator judges the candidate. An item stacked on one ahead that changes the
same inputs is derived again by the integrator.

Those actions run in a worktree the preflight keeps for them (`door-generates`), one making at a time. The call that lays
the candidate out itself is `bx --land-preview <commit> --onto main` (bx RFC 0024, 4.5h), and it was asked for some hours of
2026-12-26. Up to bx 45 it writes the queue's merge drivers into the clone's `info/attributes`, which every worktree of
the clone reads over its `.gitattributes`, and gate 0d then refuses each of their merges. bx 46 gives them to the preview's
own worktree. Once it is installed the preview is asked again and the worktree goes.

**The preflight asked is main's** (`land.sh`, step `door`). Until 2026-12-25 `land.sh` ran the folder's copy, so a
repair of the preflight reached an item only once its branch had merged it: an item whose branch left main before
the gates were asked of the merge was judged over the range from its merge base and ran sixteen selftests of
modules main had changed, in 928 seconds, a day after the repair landed. `land.sh` takes `scripts/` out of the tip it
fetched into its git directory and runs the preflight there, on the folder's commits. The judge is main's and
what it judges is the merge: the gates' scripts are the merge's, and an item that changes the preflight or a module of
it is judged by that module's selftest there (gate `arms`). An item that changes how a gate is called keeps the
old call for one landing, since main's list calls it. A preflight that cannot be taken out or run ends the call with
nothing submitted, never in the folder's copy. `land.sh` itself is still the folder's.

**One tip is asked alone before it is given to anyone** (`land_preflight.py --tip`). An item its author hands to
another session to land was told what a gate says of it only at that session's submission. `--tip` is `--check`
with nothing around the commit: git's merge onto main as the clone holds it, the hook's gates and `TIP_GATES` on
that merge, the size register there. The list of gates is `--check`'s own, so a gate added to either is in both. It
asks neither the queue nor the remote nor the fleet, builds nothing (`WZ_TOOL_BUILD=none`: a gate whose binary is
not kept is not judged, and the end is 2), and writes a temporary directory and the machine's caches, never a ref,
the index or a file of the checkout. What an item ahead makes of it is left to the submission.

Only an item ahead that changes a path the item changes is merged: one
that changes none of them decides neither a conflict nor what is left. What paths do not show, a
directory one item renames and another adds to, is the integrator's to say. On 2026-12-11, sixteen
items ahead took 44 of the preflight's 47 seconds; eighteen take one of six.

**The bx.toml main would hold is read as the integrator reads it** (`declaration_refusal`). The
integrator reads `[land]` of main's bx.toml before any item, with a reader that refuses a key its
release does not know. On 2026-12-11 an item landed one (`packages` of an action), and from then on
the queue returned every item, the one that took the key out among them; the shell's `bx` had only
warned. The item that lands such a file passes, so it is refused before it is submitted: where an
item changes bx.toml, the preflight gives the file the merge makes to `bx-fleet decl validate`, the
integrator's own parse in the installed release. An item that leaves bx.toml alone is not asked,
whatever main's says, and one that repairs main's passes.

**A refusal ends the hook in 1** (`scripts/lib/push-verdict.sh`, held by `push_verdict_gate.py`).
The integrator reads the hook's status as 0 passed, 1 refused, 2 or more not judged (bx RFC 0024,
4.5), and a candidate not judged is neither narrowed to an item nor returned. The hook ended in the
number of gates that refused, so two refusals on 2026-12-11 were "not judged" and held the queue for
an hour. It ends in 1 whatever the number; 2 is for a tool the machine lacks or an input that could
not be read. The derive actions and the merge drivers need no such care: any status but 0 is the
action's or the merge's failure there.

**A gate's program holds none of the hook's pipe** (`_prepush_judged`, the same file and gate). git
reads the pipe until every process that holds it is gone, so a process a gate left running would hold
the push after the hook had ended. What a gate prints goes to a file and is said when it ends.

## 9. Relation to other designs

- docs/design/ledger-entry-at-author-time.md (2026-12-04, no code) moves the append, with its gates,
  into the author's commit. That runs on the session machine exactly what section 2 gives the
  integrator, so its section 1 is superseded by this design for where the gates run. Its aim for the
  integrator (no fleet action and no hooked commit per item in the serial section) stands, and its
  bx request (`[land] stamp`) serves it equally when the stamp runs the filing, with its gates, in
  the integrator's own worktree.
- The descriptor's own commit (step 5) paid `validate_once`'s miss while its key was the whole
  checkout (13 s on this workstation for this design's own commits). Since 2026-12-24 the key is what
  the validator reads: the files under the scan's paths and its exclusions, the name of every other
  Rust source, and what it asks git, read in the source of the pinned build and held to a trace of a
  run (24,700 files opened, none beside them). A descriptor is none of these, so its commit replays
  the pass of the commit it stands on. `land.sh` still validates, beside the preflight, the state
  the commit will make: a branch that has just merged a ledger round has no pass of its own yet.
- What the hook asks of a commit that holds one new descriptor and nothing else (342 of the 370 such
  commits of 2026-12-23 and 24; the others carry test records of main's runs too, and are judged for
  them). Each check decides by the paths or the content it reads; none is passed over by an option:

  | check | a descriptor is its input | what it does then |
  |---|---|---|
  | 1, 2, 7, 8, 10, 12, 13, 14, 16, 17 | no: a manifest, a lock, Rust, shell, a module, a test record, a generated file, a package header, a merge | nothing: the staged paths name none |
  | 3 schema pin, 9 removed modules, 11 planner | no | reads the index and ends, 0.1 s each |
  | 5 identity | the commit, whatever it holds | the author's and the committer's address |
  | 6 home paths | yes | the staged text |
  | 15 what Layer C0 refuses | yes, by `prose_feature_gate`: a cargo command in the prose | that gate alone; `upstream_citation_anchor_gate` counted the whole tree for the folder that is new with the file, and leaves the pending rounds to `--prose` now |
  | 4 the store | no: the validator opens no such file | replays the pass |
- docs/design/bx-request-flow-tracing.md gives land.sh's steps spans of a trace. The records of
  section 6 are the measure asked for now, in a file a session reads with one command; when the
  spans land, a step's line and its span name the same boundaries.

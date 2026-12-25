#!/usr/bin/env python3
# SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
# SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
#
# The gate is its port, run as scripts/wz-verify.sh depth_axis_census by every
# caller of the gate. This file stays for the modules that import it until they
# are ported: lib/completeness_gate.py, lib/reason_review_pin_gate.py.

"""R2218 (no register item) — WHAT THE 86 PARTIAL GRADES ACTUALLY SAY, as three
numbers a command produces rather than a sentence somebody wrote once.

Answers item 200 of the unregistered register, which lives outside this
repository -- the position `debt_plane_census.py` and `armed_oracle_census.py`
already record for themselves. Item 200 reads:

    the BREADTH is closed and there is NO INSTRUMENT for the DEPTH ... the only
    tool is the A3 grade, which only a whole-surface re-audit overturns and no
    round does one ... so 85 is a BOOKKEEPING CONVENTION rather than the amount
    of work left.

## THE ITEM'S SHARPEST SENTENCE DID NOT REPRODUCE, and that is this file's
## first finding

Three hypotheses were probed before anything was built, and all three failed:

  * "PARTIAL is an unexamined label" -- FALSE. Every one of the 74 PARTIAL
    atoms an executing test reaches names a RESIDUAL in its own reason. Not one
    is a bare grade.
  * "the residual statements have rotted" -- FALSE. Those reasons carry 1003
    file citations; 409 resolve uniquely to a tracked wz path and NOT ONE has a
    line number past its file's end.
  * "the depth axis has no instrument at all" -- FALSE for configuration.
    `every_honoured_key_is_classified_by_what_proves_its_effect` already
    partitions all 37 honoured keys into wire / no-sink / argv-only, and its
    own doc says it was built for exactly this complaint.

⚠ A probe of the whole set found a defect in ITSELF first, and the shape is
worth carrying: matching a citation to a wz file by BASENAME resolved
`zenoh-config/src/lib.rs` onto `crates/wz-statechart-bridge/src/lib.rs` and
reported 87 out-of-bounds lines that were pure artefact. Suffix matching on the
full cited path gives 0. A loose matcher does not fail loudly; it produces a
confident wrong number.

## So what IS missing, and what this file is

Nothing measured any of the above. The numbers were true and unwatched, which
is the state item 200 describes even though its diagnosis of WHY was wrong. So
this is the depth census in the shape item 200 itself named as the next
instrument -- y842's config census applied one axis over: a denominator the
tree derives, a numerator it derives, and the remainder pinned as a SET.

⛔ A THIRD AXIS WAS BUILT AND THEN REMOVED, and the removal is the sharper
lesson. It asked whether each PARTIAL reason NAMES A RESIDUAL, and on its first
run it flagged `platform-macos` and `platform-windows`. Reading them showed the
flag was the axis's fault: both reasons are dense with state -- each carries a
CORRECTION recording that its own blocker turned out to be FALSE -- and they
merely spell it in words the axis had not been given. That axis was a KEYWORD
SWEEP wearing a gate's clothes, and open-debt item 190 already records that a
keyword sweep is structurally a FLOOR. A vocabulary of accepted words is an
exemption list with the polarity reversed, so it went out rather than growing.
What it noticed is worth a reader's attention and is recorded in the ledger as
an observation, which is where an unmeasured thing belongs.

Two axes, each a partition with no exempt bucket:

  REACH     Every PARTIAL atom, by whether an executing test names a symbol its
            own `cfg` gates -- `atom_test_graph`'s derivation, which
            `audit-catalog-status.sh` already trusts for COMPLETE and has never
            asked of PARTIAL. Three classes: reached, owned-but-unreached, and
            no-owned-symbol (the derivation declining to answer, which is
            counted rather than hidden).

  CITATION  Every wz-path file citation in a PARTIAL reason resolves to exactly
            one tracked file, and any line number it carries is inside that
            file. A citation no tracked file answers is not judged HERE, and
            the reason has changed since R2215 measured that the vendored
            trees hold no zenoh: the oracle for an upstream claim is the
            pinned zenoh source tree that `upstream_citation_anchor_gate`'s
            `upstream_root()` resolves, and `store_reason_citation_gate` grades
            every live reason against it. This census runs where that tree is
            not provisioned, so it asks only the anchor gate's own grammar
            (`resolved_spans`) whether the citation is one that gate looks up.
            One that is counts as upstream; one that is not is a path NO oracle
            reads, and that count is pinned like the others.

## The pins, and why every one of them is two-directional

Each axis is pinned at what it measures today and the pin is enforced in BOTH
directions, on `C1bz`'s contract: a count that rises is something this change
added, and one that falls is something it repaired -- which lowers the pin in
that same commit. A one-directional pin is a number nobody has to keep true.

⚠ The pins are NOT a pass. A PARTIAL atom an executing test reaches is one
whose grade rests on its stated residual and on nothing else, and that is 74 of
86. Moving one of those to COMPLETE is the work; this file makes the size of it
a number, which is all item 200 asked for and all this can honestly give.
"""

from __future__ import annotations

import argparse
import collections
import json
import pathlib
import re
import subprocess
import sys
import typing

sys.path.insert(0, str(pathlib.Path(__file__).resolve().parent))

import atom_test_graph  # noqa: E402
import test_sources  # noqa: E402
import upstream_citation_anchor_gate as anchor_gate  # noqa: E402

ROOT = pathlib.Path(__file__).resolve().parents[2]
STORE = "docs/.atomic/workspace.atomic.json"

# The inventory holds three kinds under one prefix space. An ATOM is defined by
# exclusion, exactly as `inventory_kinds.is_atom` defines it -- restated here
# rather than imported because that module reaches the store through
# `mnemosyne-cli`, and this gate reads the tracked file so Layer C0 needs no
# binary. The two prefixes are the same two.
PRESET_PREFIX = "preset-"
DEBT_PREFIX = "debt-"

# The head token of a reason is its TAG. Taken from `inventory_kinds`'s own
# rule: a tag is a SLOT, never a word that happens to occur later -- a reason
# routinely discusses the grades it does not carry.
HEAD_TAG = re.compile(r"\s*([A-Za-z][A-Za-z0-9-]*)")

# A file citation, with an optional line. The path may carry directories, and
# it MUST, for the reason the header gives: a bare basename matched against
# this tree resolves an upstream file onto an unrelated wz one.
#
# The extension must END the token. Without the lookahead the prefix of any
# dotted word starting with `c`, `h` or `rs` reads as a file: a session FSM
# event spelled with its `.close` suffix became a `.c` citation, and so did the
# `[patch.crates-io]` table name. Each landed in the zero-candidate bucket and
# was reported as an upstream claim nobody judged, where it was no citation.
CITATION = re.compile(
    r"\b((?:[A-Za-z0-9_.-]+/)*[A-Za-z0-9_.-]+\.(?:rs|c|h))(?![A-Za-z0-9_])(?::(\d+))?"
)

# R2218 — pinned at what the tree measures today. Two-directional; see header.
#
# R2219 — 74 -> 73, and it is the first time this pin has moved for the reason
# the header says it should: `scouting-responder` left PARTIAL for COMPLETE
# because its ONE named residual was CLOSED, not relabelled. Upstream elects the
# reply's source socket by longest-octet match against the asker
# (`get_best_match`, zenoh `net/runtime/orchestrator.rs:1113-1134`) and wz
# answered from the group socket it received on; it now elects, the demo binds
# the sockets to elect from, and a Layer M leg watches two askers on two
# addresses each get the nearer one. The total falls with it, 86 -> 85.
#
# R2220 — 73 -> 72, the second move, for the same reason: `routing-namespace`'s
# residual was ONE named axis (the per-message-type diff against upstream
# `net/routing/namespace.rs`), that diff was walked arm for arm, and the two
# gaps it found were CLOSED rather than re-described. The total falls with it,
# 85 -> 84, and the citation pin below falls because that reason's two wz
# citations left the PARTIAL corpus with it.
# R2333 — 407 -> 405 and 86 -> 85, and NEITHER move is this round's own work.
# The measurement moved in R2332 (`transport-stats cited a zenoh file gone at
# the pin`), which re-cited that atom's reason and did not move the pins with
# it; the ratchet caught it exactly as designed, on the next run. The pins move
# here because this is the commit that publishes that one.
#
# What left, read out of the two revisions rather than inferred: the reason
# dropped `wz-session-core/src/stats.rs` for the repo-rooted
# `crates/wz-session-core/src/stats.rs` (still one wz citation, so no move from
# that pair), dropped the four line-form citations `drive.rs:76`,
# `session_actions.rs:1426`, `stats.rs:34` and `stats.rs:50`, and gained two
# rooted UPSTREAM paths (read as upstream, not judged) plus a bare `stats.rs`.
# Two wz citations and one ambiguous one net out of the corpus.
#
# Those two upstream paths are deliberately NOT spelled here. Writing them would
# make this comment itself an upstream citation in bare form, which is the
# R2241 class -- `upstream_citation_anchor_gate.py` counted exactly that and
# redded on 60 -> 62 while this note was being written. A gate's own prose is
# tracked text like any other; the repair is to stop making the claim, not to
# re-anchor a claim this file has no reason to make.
# R2337 — 405 -> 408, and unlike R2333 this move IS the round's own work.
# `routing-router`'s reason gained an appended CORRECTION that re-measures its
# four residual clauses against the pin, and three of them cite a wz file to say
# so: the run-mode table that maps the star router to the Peer wire value, the
# module declaration that puts the dual-mesh forwarder behind its sibling
# feature, and the arm that selects the no-op forwarder without `routing-routes`.
# Three clauses that HOLD, each now naming the line that shows it. The fourth
# clause was withdrawn and cites upstream only, so it moves nothing here.
#
# The withdrawn clause's upstream paths are deliberately NOT spelled here, for
# the reason the R2333 note above gives: a gate's own prose is tracked text, and
# writing them would make this comment a bare upstream citation. That is the
# R2241 class, and it has now recurred five times; the repair is to not make the
# claim. PIN_AMBIGUOUS does not move -- the three additions are all rooted at
# `crates/`, so none of them is ambiguous.
# R2340 — 408 -> 409, one citation, from `access-acl`'s appended CORRECTION.
# Its two `WHAT REMAINS` clauses were re-measured against the pin and both hold;
# the wz half of the subject-axis clause is the access-control crate's own
# module doc, which states the missing axes about itself in three places, so the
# correction cites that file to show the claim rather than assert it. The other
# clause's wz half is a Cargo feature list, which is not a citation, and every
# upstream half is anchored and reads as upstream -- so one citation, not five.
#
# PIN_AMBIGUOUS does not move, and that is worth a sentence because the first
# draft of this correction moved it. That draft wrote the crate's file as a bare
# `lib.rs`, which matches many tracked files and is counted as ambiguous rather
# than guessed at, and it shortened an upstream path to `interceptor/mod.rs:133`
# -- which resolves to a WZ file, so the atom would have been recorded citing wz
# code for a claim about zenoh. Both were repaired in the prose (full paths, one
# each way) rather than absorbed by moving the pins to match, which is the same
# repair the R2333 and R2337 notes above chose for the R2241 class: when a
# sentence makes a claim the gate reads differently than the author meant, fix
# the sentence.
# R2341 — 409 -> 415, six citations, from `session-extauth`'s appended
# CORRECTION. Its three residual clauses were re-measured against the pin and
# all three hold; the wz half of each is a claim about THIS tree, so the
# correction names the files that carry it -- the dispatch module and the two
# method modules for "no runtime credential mutation" and "no identity slot",
# and the session actions for the second. Six occurrences across five files,
# every one a file the sentence is actually about.
#
# PIN_AMBIGUOUS does not move, and once again the first draft would have moved
# something it should not: it wrote zenoh's interceptor path shortened to
# `interceptor/access_control.rs:210`, which resolves to the WZ file of that
# name -- the identical mistake R2340's note above records, made again one round
# later while writing about citation rot. It was caught BEFORE the store was
# touched, by running this file's own classifier over the draft, which is the
# step R2340's carry added to the procedure. That step has now paid for itself
# on its first use; the repair was again in the sentence, not in a pin.
# R2342 — 415 -> 416, ONE citation, from `router-multicast-faces`'s appended
# CORRECTION. Its third clause is a claim about this tree alone (the multicast
# egress core is gated on the transport feature rather than on the atom's own,
# so turning the atom off leaves the plane in place), and the correction names
# the file that carries it. Everything else that correction adds is upstream.
#
# Worth recording for whoever reads that atom next: the four line numbers the
# clause cites have ALL drifted, and this file's own wz-citation check cannot
# see it. The check asks whether a cited line is past the end of its file; the
# file is 13060 lines and the four are at :527, :542, :2736 and :2757, so every
# one of them resolves, is in range, and points at something else. That is the
# same rot R2339-R2341 measured in UPSTREAM citations, here in wz ones -- which
# is worth saying explicitly, because "415 wz citation(s) resolve and none
# points past its file's end" is a true sentence that sounds like more than it
# is.
# R2343 — 416 -> 418, two citations, from `router-multicast-faces`'s appended
# CORRECTION, which WITHDRAWS its mis-scoped-gate residual. The withdrawal rests
# on where the egress plane is exercised, so the correction names the forwarder
# that carries the calls and the integration file that gates itself without the
# atom. Both are wz files the sentence is about; nothing upstream moved.
#
# This is the first round in this run that withdraws a clause rather than
# confirming one, and the first whose correction adds no upstream anchor --
# the claim is about this tree alone, so `ANCHORED_FLOOR` does not move either.
# R2344 — 418 -> 419, ONE citation, from `router-multicast-faces`'s appended
# CORRECTION recording that its last two residuals are ORDERED rather than
# siblings. The wz half of that argument is the ACL enforcer's subject
# early-return, so the correction names the file that carries it; the two
# upstream halves are anchored and read as upstream.
# R2350 — 72 -> 70 and 419 -> 408, and only HALF of that is this round's work.
# The two components were measured separately, at e697fab0 and here, rather
# than inferred from one delta:
#
#   R2349 moved reached 72 -> 71 and citations 419 -> 416 by anchoring six
#   rotted zenoh citations and fencing a scope, and did not move the pins with
#   it. The ratchet caught it exactly as designed, on the next push. The pins
#   move here because this is the commit that publishes that one — the R2333
#   shape.
#
#   R2350 moves reached 71 -> 70 and citations 416 -> 408. Both are ONE atom
#   leaving the corpus: `storage-history` went PARTIAL -> COMPLETE because its
#   single named residual was CLOSED, not relabelled (a History::All delete is
#   now a versioned tombstone, so history survives it and an out-of-order older
#   put is stored without resurrecting the key). Its reason carried EIGHT
#   citations that resolve to a tracked wz file — storage_backend.rs:120,
#   storage_state.rs:310, storage_history.rs:91, storage_state.rs:436,
#   storage_service.rs:657, storage_history.rs:125, storage_history.rs:34 and
#   tests/wz_storage_history_serves_pico_zget.rs — and all eight left the
#   PARTIAL corpus with the atom, the same way R2220's two did. The total falls
#   with it, 83 -> 82.
# R2351 — 70 -> 69 and 408 -> 403, ONE atom leaving the corpus and nothing else.
# `storage-aligner` went PARTIAL -> COMPLETE because all three of its residual
# clauses resolved: the named AV5 residual was IMPLEMENTED (a registered
# wildcard update is now derived as a replication event, fed to BOTH the digest
# and the aligner, and answerable on retrieval), and the other two were REFUTED
# by measurement (the "stale" kernel doc had already been corrected; Layer C1z
# is hosted, ci.yml runs it).
#
# The delta was PRE-COMPUTED with this file's own classifier before the store
# was touched — `citation_audit` over the single atom returned (wz 5,
# ambiguous 0, upstream 1) and `reach_partition` placed it in `reached` — and
# then re-measured after, which is what the two numbers below record. Doing it
# in that order is the R2340 step: the same run that grades the corpus can
# grade a draft, so a pin move stops being a guess about a delta. It also
# separates the components the R2350 way: this round edited no other atom's
# reason, so the whole of both moves is this one atom, and PARTIAL falls 82 ->
# 81 with it.
# R2352 — 69 -> 68 and 403 -> 402, again ONE atom leaving the corpus and
# nothing else. `storage-mgr-wildcard-updates` went PARTIAL -> COMPLETE: its one
# named residual (dispatch-on-override-kind) was IMPLEMENTED — the backend op
# now dispatches on the INCOMING kind while the value and timestamp come from
# the override, so a concrete Put shadowed by a wildcard-delete materializes as
# upstream's empty-payload put rather than as a tombstone — and the
# JUSTIFICATION that clause carried was REFUTED at the pin: upstream logs that
# event as a plain Put and stores a put, so it is consistent in the very place
# the clause called it inconsistent.
#
# The two components are SEPARATED, not inferred from the total. The reason's
# citation TOKENS are byte-identical before and after (measured: the same four
# `path:line` tokens in both), so neither move comes from editing prose — the
# whole of both is the atom leaving the population, carrying its single wz
# citation (`storage_state.rs:515-551`; its other three tokens are upstream or
# root-less and were never in this count). PARTIAL falls 81 -> 80 with it.
# R2353 — 68 -> 67 and 402 -> 399, ONE atom leaving the corpus.
# `transport-link-unixsock` went PARTIAL -> COMPLETE: its last residual (no
# cross-process flock lock-file lifecycle, and no `del_listener`) was
# IMPLEMENTED — `bind_unixsock` now takes an exclusive non-blocking `flock` on
# `{path}.lock` BEFORE it unlinks a stale socket, and the new owning
# `UnixsockListener` unlinks the socket on close/drop — while the entry's
# "LOCAL-ONLY: lane C1aa absent from ci.yml" clause was REFUTED by measurement
# (ci.yml has carried that lane since R311y413).
#
# The components are SEPARATED, not inferred from the total, and the citation
# half was measured with THIS module's own regex against the pre-change reason
# rather than eyeballed: that reason held four citation tokens, of which
# `unicast.rs` is upstream (0 candidates) and `unixsock_pipeline.rs:94`,
# `session_open.rs:816-819` and a bare `session_open.rs` each resolve to one
# tracked file — exactly the 3 this move drops. The reason's own tokens are
# UNCHANGED by the rewrite (the historical prose is preserved verbatim), so
# neither move comes from editing prose. PARTIAL falls 80 -> 79 with it.
# R2354 — 67 -> 66 and 399 -> 393, ONE atom leaving the corpus.
# `storage-replication` went PARTIAL -> COMPLETE: its one REMAINING clause (the
# recompute-not-incremental-log divergence) was IMPLEMENTED — the digest is now
# read off a `ReplicationLog` whose `(interval, sub-interval)` buckets the write
# paths keep XOR-maintained, instead of being rebuilt from the stored set every
# publication cycle.
#
# The components are SEPARATED and were measured BEFORE the reason was
# rewritten, with this module's own `reach_partition` and `citation_audit` run
# against the pre-change entry rather than inferred from the total: the atom sat
# in `reached` (so that count loses exactly 1) and its reason held ELEVEN
# citation tokens, of which 6 resolve to one tracked wz file and 5 read as
# upstream — exactly the 399 -> 393 and the unpinned 533 -> 528 this move makes,
# with no token left unaccounted for. The round's appended prose adds no
# `path:line` token at all (upstream claims are written in the anchored ``path`
# @ `needle`` form), so neither move comes from editing prose. PARTIAL falls
# 79 -> 78 with it.
# R2357 — `declare-queryable` left the PARTIAL population (COMPLETE), so these
# three fall with it and NOT because any prose was edited: reached 66 -> 65 (it
# was one of the atoms an executing test reached), wz citations 393 -> 384 and
# ambiguous 83 -> 85 -> 83, all of them citations that entry carried. PARTIAL
# falls 78 -> 77 with it. Its residuals were each discharged and re-checked by
# command -- the Mapping-bit witness passes with its negative control, the
# ext_qos tests red under a mutation of the extension id, the distance clause
# was already rejected by measurement, and the QUERYABLES-interest consequence
# is owned by `declare-interest` and stays open there.
# R2359 — `liveliness-history` left the PARTIAL population (COMPLETE), so these
# three fall WITH the atom and not because any prose was edited. Measured with
# this module's OWN `reach_partition` and `citation_audit` against the entry as
# it stood BEFORE the reason was rewritten, the discipline R2354 records above:
# the atom sat in `reached` (so that count loses exactly 1) and its reason
# carried 7 citations resolving to one tracked wz file plus 2 ambiguous ones —
# exactly the 384 -> 377 and 83 -> 81 this move makes. The 11 upstream-read
# tokens it also carried leave the unpinned total (522 -> 511). Nothing the
# round APPENDED can move these: the census reads PARTIAL entries only, so a
# COMPLETE atom's reason is outside the population by construction. PARTIAL
# falls 77 -> 76 with it.
# Its last standing clause was closed as PARITY by re-measuring both references
# at the pin (zenoh and pico each replay REMOTE tokens only), and the round
# closed a gap no clause had named — a historical delivery reaching a
# future-only subscriber — damage-bound by two separable probes.
# R2361 — 377 -> 380, and NOTHING ELSE MOVES. `transport-link-serial` stays
# PARTIAL, so its reason stays in this population; the round re-measured its
# three "STILL PARTIAL" clauses and the correction it appended cites three
# TRACKED wz files it had not cited before (`serial_pipeline.rs`,
# `session_open.rs`, and the pico-serial interop test). Derived with this
# module's OWN `citation_audit` over that atom alone, before and after: wz
# 2 -> 5, ambiguous 0 -> 0, upstream 3 -> 6 -- so the +3 here is exactly this
# atom's and the ambiguous pin is untouched.
#
# The correction also names three files that are NOT tracked and so land in the
# unpinned upstream bucket rather than here: the zenoh serial link, and two
# zenoh-pico paths. The pico ones look tracked and are not -- `vendor/zenoh-pico`
# is a SUBMODULE, so `git ls-files` yields the gitlink and never the files under
# it. Worth writing down, because a pico citation reads as upstream to this gate
# while reading as in-tree to a person.
#
# ⚠ R2360 pushed this gate RED and this round paid it, by DELETION rather than by
# moving the ambiguous pin: that round's correction requoted the stale citation
# `<lib file>:400-414` in order to say it was stale, and a requote is another
# OCCURRENCE -- one whose bare filename end-matches many tracked crates, so it
# landed in the ambiguous bucket (81 -> 82). The requote is gone and the count is
# 81 again. The lesson is the standing one: to correct a citation, describe it;
# do not reproduce it in citable form.
# R2362 — `ext-pubsub-serde-codec` goes PARTIAL -> COMPLETE, so its reason
# leaves this population entirely and takes its citations with it. PARTIAL
# falls 76 -> 75; REACHED falls 64 -> 63, because that is the bucket the atom
# sat in. Its citation contribution was measured with THIS module's own
# `citation_audit` over that atom alone, BEFORE the reason was rewritten: wz 3,
# ambiguous 0, upstream 9 — so wz citations fall 380 -> 377 and the ambiguous
# pin does not move, which is exactly what the run then printed. UNREACHED and
# NO_SYMBOL are untouched.
#
# The round closed the atom's LAST residual clauses: the format's `VarInt` was
# routed through the PROTOCOL varint SSOT and diverged from upstream's LEB128
# above 2^63 (reachable, because `VarInt` is public `Serialize` surface), and
# six type/hook families upstream carries had no wz counterpart. The instrument
# is a derived-population gate over both serialization modules rather than a
# reading of the residual prose, for the reason this file exists at all.
# R2363 — `transport-link-unixpipe` goes PARTIAL -> COMPLETE, so its reason
# leaves this population and takes its citations with it, while the SAME round
# ADDS a residual to `transport-link-serial`, which stays PARTIAL. The two move
# in opposite directions and the net is what the pins record, so both halves are
# measured separately with this module's own `citation_audit` rather than read
# off the net: the retiring unixpipe reason carried wz 4 / ambiguous 0, and the
# serial reason goes wz 5 -> 8 (ambiguous 0 both ways). 377 - 4 + 3 = 376, which
# is what the run then printed. PARTIAL falls 75 -> 74 and REACHED 63 -> 62,
# because REACHED is the bucket unixpipe sat in; UNREACHED, NO_SYMBOL and the
# ambiguous pin are untouched.
#
# The round built the atom's one live residual -- zenoh's `file_mask` locator
# config key, which wz wrote as a literal 0o600 and read nowhere -- and its
# other two clauses were re-measured and found already dead. The instrument is
# `upstream_link_config_keys_gate.py`, which derives the population this
# residual belonged to (every key an upstream link crate declares in its own
# `pub mod config`) rather than grading the one key that was noticed; that
# derivation is what found the serial residual this round had to add.
# R2364 — `runtime-coop` goes PARTIAL -> COMPLETE, so its reason leaves this
# population and takes its citations with it. Only ONE atom moves this round
# (none gained a residual), so the net IS the single half; it was still
# measured with this module's own `citation_audit` over that atom alone,
# against the PRE-rewrite reason read out of `HEAD`, rather than subtracted
# off the totals: wz 3, ambiguous 0, upstream 0. 376 - 3 = 373, which is what
# the run then printed. PARTIAL falls 74 -> 73. The bucket that empties is
# NO_SYMBOL, 10 -> 9 -- `runtime-coop` had no symbol this derivation could
# own, which is itself the honest record of what the atom was: an executor
# whose residual was a MISSING call site, and a call site that does not exist
# has nothing for a symbol derivation to name. REACHED, UNREACHED and the
# ambiguous pin are untouched.
#
# The round closed the atom's sole residual -- "the zenoh session can never
# ride this executor" -- by adding a !Send task pool (`CoopLocalSet`) beside
# the `Runtime` contract rather than by weakening it, and the spawn call site
# the residual counted as zero now exists. The instrument is a test that
# witnesses the session holding a live slot in the pool and advancing one
# iteration per executor pass, with three compiled control probes, because
# "it is spawned" is a claim about SCHEDULING that a passing smoke over the
# old synchronous driver would have reported green either way.
# R2365 — NO reason prose moves this round, so the citation pins hold at 373 /
# 81. What moves is the DERIVATION under all three reach buckets:
# `atom_test_graph` gained ARM 3, which credits a feature with the API of the
# in-tree crates only IT pulls. A feature whose whole implementation is an
# optional dependency writes no `#[cfg]`, so ARM 1 saw nothing and the atom
# landed in NO_SYMBOL for a property of the instrument rather than of the atom.
#
# ⚠ That is a correction to what R2364 wrote four paragraphs above. It read
# `runtime-coop`'s empty bucket as "the honest record of what the atom was --
# a residual that was a MISSING call site, and a call site that does not exist
# has nothing for a symbol derivation to name". The call site did exist by
# then; the derivation could not see the crate it lives in. The bucket was
# measuring the reader.
#
# SIX atoms leave NO_SYMBOL, 9 -> 3: `api-compat-c`, `api-compat-pico`,
# `rest-http-bridge` and `runtime-tokio` land in REACHED because a lane already
# names their crates' API, and `platform-freertos` / `platform-zephyr` land in
# UNREACHED because nothing does. A seventh atom,
# `storage-mgr-dynamic-volume-loading`, moves UNREACHED -> REACHED: it owned
# cfg symbols no test named, and its exclusive crate's API is named.
# So REACHED 62 -> 67 (+4 from no-symbol, +1 from unreached), UNREACHED 2 -> 3
# (-1 out, +2 in), NO_SYMBOL 9 -> 3. Each bucket is derived, not netted.
#
# The three that REMAIN in NO_SYMBOL are the honest residue and name their own
# reason: `declare-final` gates a seam whose cfg is an `any(..)` arm it does
# not own, and `platform-macos` / `platform-windows` forward to no crate at
# all. None of the three is a dep-forwarding feature, so ARM 3 does not reach
# them and must not appear to.
# R2366 -- `runtime-tokio` CLOSED, so it leaves the PARTIAL population entirely
# and takes its own row with it. It sat in REACHED (67 -> 66) and its reason
# carried exactly one AMBIGUOUS citation and one upstream one (81 -> 80), which
# was ATTRIBUTED rather than netted: running `citation_audit` over that atom's
# OLD reason alone answers (0 wz, 1 ambiguous, 1 upstream), so the wz-citation
# pin correctly does not move and the other two move by exactly that row.
# R2368 -- `declare-final` CLOSED, so it leaves the PARTIAL population and takes
# its row with it, exactly as `runtime-tokio` did above. ATTRIBUTED, not netted:
# `atom_test_graph.graph()` gives it 0 owned symbols, so it sat in NO-SYMBOL
# (3 -> 2) and never in REACHED or UNREACHED, which is why those two do not move.
# Running `citation_audit` over its OLD reason ALONE answers (9 wz, 0 ambiguous,
# 13 upstream): the wz pin therefore falls by exactly 9 (373 -> 364) and the
# AMBIGUOUS pin correctly does not move at all. Its NEW reason's own 3 wz
# citations are not counted here because this census reads PARTIAL reasons only.
# R2369 -- `liveliness-subscriber` CLOSED, same shape again and ATTRIBUTED the
# same way. `atom_test_graph.graph()` gives it 29 owned symbols with 24
# referenced, so it sat in REACHED (66 -> 65) and neither NO-SYMBOL nor
# UNREACHED moves. `citation_audit` over its OLD reason ALONE answers (9 wz, 0
# ambiguous, 15 upstream), so the wz pin falls by exactly 9 (364 -> 355) and the
# AMBIGUOUS pin again does not move at all.
# R2371 -- `transport-stats` CLOSED, the same shape a third time and ATTRIBUTED
# the same way rather than netted. It owns symbols that tests reference, so it
# sat in REACHED (65 -> 64) and neither UNREACHED nor NO-SYMBOL moves. Running
# `citation_audit` over its OLD reason ALONE answers (3 wz, 1 ambiguous, 2
# upstream), so the wz pin falls by exactly 3 (355 -> 352) and -- unlike the two
# closes above -- the AMBIGUOUS pin DOES move, by exactly 1 (80 -> 79). Its NEW
# reason's citations are not counted here: this census reads PARTIAL reasons
# only, and that atom is no longer one.
# R2374 -- every pin here STAYS, and the round it stayed through is worth a note
# because the number moved twice on the way. `adminspace-read` and
# `adminspace-write` both gained a CORRECTION and both stay PARTIAL, so
# REACHED / UNREACHED / NO-SYMBOL cannot move; the wz count went 352 -> 354 on the
# first draft of those corrections and came back to 352 when their upstream
# citations were removed. They were removed because `upstream_citation_anchor_gate`
# refused them: the adminspace runtime module was named WITHOUT its root, both
# root-less ratchets are exactly on budget, and that gate's instruction is to
# repair the citation rather than raise the budget. The facts those sentences
# rest on are cited, with their roots, earlier in each reason.
# ⚠ R2385 -- the sentence above HAD WRITTEN THAT PATH OUT while explaining its
# removal, so it re-entered the very residue it was describing. Fourth sighting
# of the class (R2241, R2318, R2371, here), and the first in THIS file. Described
# now, never written. It is one of the occurrences debt 667 enumerates.
# R2385 -- `declare-keyexpr` CLOSED, and the pins move for TWO reasons at once,
# which is why both are written down instead of one number being adjusted.
#
# THIS ROUND'S OWN DELTA, attributed the way every entry above attributes its
# own: the atom sat in REACHED (it owns 57 symbols, all 57 referenced by tests),
# so REACHED falls by exactly 1 and neither UNREACHED nor NO-SYMBOL moves.
# `citation_audit` over its OLD reason ALONE answers (7 wz, 1 ambiguous, 9
# upstream), so the wz pin falls by exactly 7 and the AMBIGUOUS pin by exactly 1.
#
# ⚠ THE INHERITED DRIFT, which this round ADOPTS rather than hides. These pins
# were last correct at R2374. SEVEN atoms closed after it without following them
# down -- `session-reconnect` (R2376), the four `transport-link-*` (R2380), and
# `declare-token` / `declare-subscriber` (R2383) -- so REACHED had already fallen
# 64 -> 57 before this round touched anything, and the wz / ambiguous pins
# 352 -> 312 and 79 -> 75. The arithmetic is checkable: 64 - 7 = 57, which is what
# the census printed at this commit's parent. The gate has therefore been RED on
# the hosted run for four rounds, seen by nobody, which is the cost of a pin that
# only the lane can check. The numbers below are the MEASURED values after this
# round's mutation; the seven-atom part of the fall is bookkeeping, not a
# measurement this round made.
# R2394 -- `access-downsampling` RE-GRADED against the pin (open-debt item 675),
# and as at R2385 the pins move for two reasons at once, so both are written.
#
# THIS ROUND'S OWN DELTA, measured with this file's own `citation_audit` over the
# atom's OLD and NEW reason alone: 3 wz / 2 ambiguous before, 6 wz / 1 ambiguous
# after, so the wz pin rises by exactly 3 and the AMBIGUOUS pin FALLS by exactly
# 1. REACHED does not move at all -- the atom is COMPLETE and was already outside
# the PARTIAL population this axis counts, which is also why renaming its
# `message_kind` to `message_kinds` moves nothing here: a store-wide read shows
# that symbol cited by this atom and no other.
#
# THE INHERITED DRIFT, adopted rather than hidden, exactly as the R2385 entry
# above had to adopt its own. These pins were last correct at R2385. Since then
# R2390 closed `transport-multicast`, which was a REACHED member, so REACHED had
# already fallen 56 -> 55 before this round touched anything; and R2386-R2393
# rewrote reasons without following the citation pins, which had already carried
# wz 305 -> 311 and ambiguous 74 -> 76. The arithmetic is checkable against this
# commit's parent and this round's own delta: 311 + 3 = 314 and 76 - 1 = 75,
# which is what the census prints here. The gate has therefore been RED on the
# hosted run since R2390 with nobody reading it -- the same cost the R2385 entry
# recorded, for the same reason, four rounds later.
#
# Round 2412 -- `locator-iface` re-declared at the pin (open-debt item 675).
#
# THIS ROUND'S OWN DELTA ON EVERY AXIS HERE IS ZERO, and that is derived, not
# assumed: `locator-iface` is graded COMPLETE, and `partial_atoms()` admits only
# PARTIAL reasons, so a rewrite of that atom's whole reason -- fourteen new
# anchored citations included -- cannot reach any count on this page. The census
# printed 315 both before and after the mutation, which is the check.
#
# THE INHERITED DRIFT, adopted rather than hidden. The wz pin has been ONE low
# since `5c6446bc` (ledger `Round 2405`, `access-extauth-usrpwd` verified in
# full), which took that atom from 4 wz citations to 5 without moving the pin.
# That is the whole of the +1: replaying every store-touching commit since the
# pin was last set through this file's own `citation_audit` moves the count at
# exactly one commit and no other. Six rounds ran red on the hosted lane behind
# it, which is the cost this gate's own message names and the reason it is
# adopted HERE rather than filed for later -- the attribution is in hand now.
#
# Adopting a neighbour's drift is what the R2394 block above did for R2386-R2393
# and the R2385 block before it. The rule the three share: the pin moves with a
# NAMED mover, so the next reader can tell an unpaid measurement from an unread
# one.
#
# Round 2417 -- `transport-multicast` re-declared at the pin (open-debt item
# 675), and this round's OWN delta on every axis here is ZERO, derived the same
# way `Round 2412` derived its own: that atom is graded COMPLETE, and
# `partial_atoms()` admits only PARTIAL reasons, so rewriting its whole reason
# -- nine new anchored upstream citations included -- cannot reach any count on
# this page. The census printed wz 301 / ambiguous 73 both before and after the
# mutation, which is the check.
#
# THE INHERITED DRIFT, ADOPTED WITH BOTH MOVERS NAMED, because the attribution
# is in hand rather than guessed. Replaying every store-touching commit since
# the pin was last set through this file's own `citation_audit` moves the count
# at exactly TWO commits and no other:
#
#   * the commit that re-declared `adminspace-metrics` (ledger `Round 2414`)
#     -- wz -8, ambiguous -2;
#   * the commit that re-declared `adminspace-core`   (ledger `Round 2415`)
#     -- wz -6, ambiguous unchanged.
#
# The arithmetic is checkable and exact: 315 - 8 - 6 = 301 and 75 - 2 = 73,
# which is what the census prints here. Both were item-675 re-gradings that
# moved the RATCHET budget in their own commit and left these pins behind --
# the same shape the two blocks above record, and for the same structural
# reason: `grading_pin_ratchet` runs in the pre-push hook while this census
# runs only in Layer C0, so a round that pays one instrument cannot see the
# other object. Layer C0 has therefore been RED for the four rounds behind
# those two commits, dying HERE before the citation gates that sit after it --
# which is why a later reader must not read a green anchor gate as evidence
# that this page was reached.
# Round 2422 -- `session-extqos` re-declared at the pin (open-debt item 675),
# and this time the mover IS this round, not a neighbour. That atom is graded
# PARTIAL, so unlike R2417's COMPLETE it sits inside `partial_atoms()` and its
# rewritten reason reaches this page directly: wz 301 -> 302, one new citation of
# `crates/wz-session-core/src/extqos.rs`, which the re-measurement names because
# the false protocol-absence sentences it corrected are in that file. Every other
# axis is UNCHANGED and that was read rather than assumed -- reached 55,
# unreached 3, no-symbol 2, ambiguous 73 all identical before and after the
# mutation, so the single-count move is the whole of this round's delta and no
# neighbour's drift is being adopted here.
# Round 2436 -- `storage-mgr-dynamic-volume-loading` re-declared at the pin
# (open-debt item 675), and as in Round 2422 the mover IS this round. The atom is
# graded PARTIAL, so its rewritten reason reaches this page directly: wz 302 ->
# 306, FOUR new citations, and they are four because the re-measurement is a
# PRODUCT change and each names a site it built or measured --
# `crates/wz-ap-demo/src/args.rs` twice (the name-keyed binding and its test
# module), `crates/wz-ap-demo/src/runner.rs` once (the duplicate-id refusal at the
# load site), and `crates/wz-session-core/src/storage_config.rs` once
# (`crates/wz-storage/src/storage_config.rs` since the server-layer split, step 9),
# which is the SEAM the atom stays PARTIAL on.
#
# AMBIGUOUS WAS MOVED AND THEN MOVED BACK, which is worth recording because the
# first reason draft raised it 73 -> 74. The cause was a bare `lib.rs:124,220` in
# the prose -- the upstream line-pair the grading citation used to name -- and a
# bare filename matches many tracked files, so it landed as ambiguous rather than
# as the upstream claim it was. Rewriting it as "lines 124 and 220 of the
# storage-manager plugin's entry module" returned the count to 73. The rule this
# instance adds to R2420's: a bare filename does not merely miss a bucket, it can
# be CLAIMED by the wrong one. Describe the path; do not type a naked basename.
# Every other axis is UNCHANGED and that was read rather than assumed -- reached
# 55, unreached 3, no-symbol 2, ambiguous 73 identical before and after.
# Round 2437 -- `session-unicast-open` re-declared at the pin (open-debt item
# 675), the mover again being this round. wz 306 -> 311, FIVE new citations, one
# per site the round built: the unknown-mandatory-extension rule and its test
# module in `crates/wz-session-core/src/ext_chain.rs`, the error variant in
# `parse_error.rs`, the call site in `inbound.rs`, and the derived recognised-id
# table in `ext_header.rs`.
#
# AMBIGUOUS HELD AT 73, and that is the R2436 lesson applied rather than
# re-learned: that round raised it to 74 by typing a bare basename into store
# prose, where it was CLAIMED as a wz citation though it was an upstream claim.
# This round's reason names upstream paths from their repository root and
# describes rather than abbreviates, so nothing landed in the wrong bucket.
# Every other axis UNCHANGED and read rather than assumed -- reached 55,
# unreached 3, no-symbol 2.
# Round 2438 -- `routing-peer` re-declared at the pin (open-debt item 675).
# wz 311 -> 314, THREE new citations, and each names a site the round used as
# evidence rather than decoration: `accept_loop.rs` @ `fn peer_loop` (the two
# false sentences this round deleted), `lib.rs` @ `pub mod linkstate_forward`
# (what refutes them), and the peer/zenohd interop test (R2236's two-leg proof
# that the deprecated key is inert, which is why this round claims no repair
# there).
#
# AMBIGUOUS HELD AT 73 for the third round running, and this time it took work:
# the first draft of the reason carried SIX unanchored upstream paths and the
# store citation gate refused it -- bare 6 -> 8, unresolved 8 -> 9. Two of them
# were bare BASENAMES (`gateway.rs`, `gossip.rs`), which is the R2436 trap, and
# one was a 1.5.0 path that cannot resolve at the pin BY CONSTRUCTION because
# the directory it names was merged away. All six were rewritten as prose
# descriptions, keeping only anchored `path` @ `needle` forms. A dead path is
# described, never cited.
# Round 2439 -- `routing-token-tables` re-declared at the pin (open-debt 675).
# wz 314 -> 315, ONE new citation: `router_forward.rs` @ `fn gateways_of`, the
# module header this round deleted a false clause from. Only one because the
# round's other work was RETIREMENT -- two residuals dropped for naming a
# capability upstream deleted -- and retiring a claim adds no wz site.
#
# AMBIGUOUS HELD AT 73 for the fourth round running.
#
# Round 2499 (open-debt item 710) -- wz 315 -> 346, THIRTY-ONE citations across
# FIFTEEN rounds, reconstructed in bulk. This is the one entry in this block
# that was not written by the round that moved the number, and the reason is
# the point: THIS AXIS WAS BLIND FOR THE WHOLE STRETCH. The leg that checks it
# sits at position 91 of `layer_c0_test_discipline`, and R2448 left that lane
# failing at leg 68 -- `wz-session-core` / `codec-fragment` declared to gate no
# public path while the scan found one -- so hosted C0 never reached this
# check again. R2498 repaired leg 68; the lane then advanced to 91 and this
# red is what it found. Every round below did the work it was FOR (the item
# 675 re-declaration ratchet, which re-anchors an atom's reason to wz sites);
# none of them was told it owed this block an entry, because nothing could
# tell them.
#
#   Round 2469  adminspace-plugins-handlers       +1
#   Round 2470  attachment-bytes                  +1
#   Round 2471  attachment-bytes                  +3
#   Round 2472  api-compat-pico                   +3
#   Round 2475  attachment-bytes                  +1
#   Round 2478  liveliness-get                    +3
#   Round 2479  adminspace-router-linkstate       +1
#   Round 2480  session-unicast-accept            +1
#   Round 2483  routing-routes                    +1
#   Round 2484  ext-pubsub-sample-miss-detection  +3
#   Round 2485  ext-pubsub-advanced-publisher     +3
#   Round 2486  ext-pubsub-advanced-history       +3
#   Round 2487  ext-pubsub-advanced-recovery      +3
#   Round 2488  ext-pubsub-advanced-subscriber    +1
#   Round 2490  session-matching                  +3
#
# DERIVED, not reconstructed from memory: every store commit in the window was
# replayed and these thirteen atoms' counts recomputed at each, by the same
# rule `citation_audit` uses. The method validates against this block itself --
# recomputing at the commit that last set the pin returns exactly 315 -- and
# the fifteen deltas sum to exactly 31, so nothing is unaccounted for.
# ⚠ ONE INFERENCE IS FLAGGED RATHER THAN HIDDEN: nine of the fifteen commits
# carry their round's own ledger key, and six changed the store WITHOUT filing
# an entry in the same commit. Those six are attributed to the first
# `docs(atomic): file Round N` commit that follows them, which is an inference
# from commit ORDER rather than a key read out of the blob.
#
# AMBIGUOUS HELD AT 73 for the fifth round running, and this time it held
# across fifteen rounds nobody was watching -- as did reached 55, unreached 3
# and no-symbol 2. Only the wz count moved, which is what a stretch of
# re-declaration rounds should do to it.
#
# R2541 (open-debt item 720) — 55 -> 54, and the three falls below are ONE
# EVENT: R2539 took `session-unicast-open` PARTIAL -> COMPLETE, so the atom left
# this census's population and took its citations with it. A count that falls
# because an atom was BUILT is the north star's own oracle moving; the pin owes
# it a move in the same commit, which R2539 did not make and hosted CI caught
# three times (run 34540131144, both C0 jobs and Layer Z).
#
# ⛔ DERIVED, not inferred from the commit subject. The R2538 store blob was
# read back out of git and this atom's reason re-audited AT THAT COMMIT by the
# same `citation_audit` the gate runs: it held wz=17 and ambiguous=2 there, and
# the pins fell by exactly 17 and 2. `reach_partition` puts the survivors at
# 54/3/2 against a population of 59, so `unreached` and `no_symbol` are
# untouched and only the reached bucket lost a member.
# ⚠ THE ATOM'S CURRENT REASON HOLDS wz=20, NOT 17, and the difference is not
# noise: R2539's last commit ("resolve the three doc links this round added")
# put three more citations into the same reason after this census had last
# passed. Reading today's text would have said the fall should be 20 and left
# three unaccounted for -- the count that matters is the one the reason held
# when the pin was last green.
#
# R2544b (the `liveliness-token` build) — 54 -> 53, the SAME EVENT SHAPE as the
# move above and paid in the SAME COMMIT this time. That atom went PARTIAL ->
# COMPLETE, so it left this census's population and took its citations with it.
#
# ⛔ R2541 had to pay this class as its own round because R2539 built an atom
# and did not move these pins; hosted CI then caught it in two C0 jobs. The
# lesson is cheap to state and was expensive to learn: BUILDING AN ATOM MOVES
# THIS CENSUS, so the build and the pin belong in one commit.
#
# DERIVED, not assumed: the pre-regrade reason was read back out of git at HEAD
# and re-audited by the same `citation_audit` the gate runs — wz=6, ambiguous=0,
# which is exactly what the two counts below fell by. `reach_partition` puts the
# survivors at 53/3/2 over a population of 58, so `unreached` and `no_symbol`
# are untouched and only the reached bucket lost its member.
#
# R2546 (the `attachment-bytes` build) — 53 -> 52, the same event shape a third
# time and paid in the same commit again. That atom went PARTIAL -> COMPLETE
# once its last clause was refuted by measurement and the carrier witnesses it
# lacked were built, so it left this population and took its citations with it.
#
# DERIVED the same way, and the arithmetic closes exactly rather than
# approximately: the HEAD blob's reason for that atom re-audited to wz=11,
# ambiguous=4, upstream=11, and it sat in the `reached` bucket — so the three
# pins below fall by 1, 11 and 4. Running the census against the stashed HEAD
# store reproduced 53 / 324 / 71 green, which is the other half of the same
# check: the fall is this atom's and no surviving atom's counts moved.
# ⚠ The NEW reason's own citations are not in any of these numbers and must not
# be looked for — a COMPLETE atom is outside this census's population, which is
# exactly why the count falls when one is built.
# R2548 (the `transport-link-vsock` build) — 52 -> 51. That atom went PARTIAL ->
# COMPLETE once its pin audit answered the four axes R2547 left open, so it left
# this population and took its citations with it. DERIVED: the HEAD blob's reason
# re-audited to wz=7, ambiguous=1, in the `reached` bucket.
# R2555 (the `ext-pubsub-advanced-history` build) — 51 -> 50, the same event
# shape a fifth time. Its last residual, the timestamped reorder buffer, was
# built, so it left this population. DERIVED: the departing reason re-audited to
# wz=23, ambiguous=0, and it sat in the `reached` bucket — so REACHED falls by 1
# and PIN_WZ_CITATIONS by 23, while UNREACHED and AMBIGUOUS correctly hold.
# R2557 (the `query-consolidation` close) — 50 -> 49, the same event shape a
# sixth time: its last residual (the group pin's missing local witness) was
# built, so it left this population. DERIVED: the departing reason re-audited
# to wz=14, ambiguous=10, and it sat in the `reached` bucket.
# R2559 (the `ext-pubsub-sample-miss-detection` close) — 49 -> 48, the same
# event shape a seventh time. Its last residual, clause (3), was disposed by
# MEASUREMENT rather than by assertion: the emptiness R2558 could not prove was
# measured false (a beacon-only publisher accepted an ill-formed derived `@adv`
# expression that the detection-on arm refused), and the refusal was built. So
# the atom left this population. DERIVED: the departing reason re-audited to
# wz=15, ambiguous=0, and it sat in the `reached` bucket — which is why
# UNREACHED and NO_SYMBOL correctly hold while both other pins move.
# R2562 (the `session-multicast` close) — 48 -> 47, the same event shape an
# EIGHTH time. Both of its standing residuals were disposed by BUILD rather than
# by re-reading: the MCU re-join exists (R2561) and the departure story gained a
# foreign witness for both halves — a real zenoh-pico peer adjudicating wz's
# announced Close and its lease expiry. So the atom left this population.
# DERIVED: the departing reason re-audited to wz=10, ambiguous=0, and it sat in
# the `reached` bucket — which is why UNREACHED and NO_SYMBOL correctly hold
# while both other pins move.
# R2564 (the `routing-token-tables` close) — 47 -> 46, the same event shape a
# NINTH time, but disposed by a route none of the eight before it used. This
# atom's single standing residual was not a capability at all: its own reason
# called it an UNDONE AUDIT, "a function-by-function diff of upstream's
# 1184-line token.rs". That sentence had ALREADY rotted — at the pin the router
# hat's token module is 400 lines — so the blocking clause described a file that
# no longer exists. The diff was performed against the pin and then MECHANISED
# (`scripts/lib/token_plane_parity_gate.py`), because a prose close would have
# begun decaying the same day. DERIVED: the departing reason re-audited to wz=4,
# ambiguous=0, and it sat in the `reached` bucket — which is why UNREACHED and
# NO_SYMBOL correctly hold while both other pins move.
# R2567 (the `access-extauth-usrpwd` close) — 46 -> 45. Its THREE residuals were
# disposed by BUILD, and the three were one base: wz had no shared credential
# store and no config-driven construction path for the auth plane, so neither a
# dictionary loader nor runtime `add_user` / `del_user` was expressible against a
# table each session OWNED by value. Building the store closed all three.
# DERIVED: the departing reason re-audited to wz=6, ambiguous=0, and it sat in
# the `reached` bucket — which is why UNREACHED and NO_SYMBOL correctly hold
# while both other pins move.
# R2570 (the `scouting-static` close) — 45 -> 44. Its ONE surviving residual was
# disposed by BUILD, and the residual's own framing was half wrong: it measured
# wz's single-session opener against pico's PEER arm, but that opener is pico's
# CLIENT arm and complete as such. What wz lacked was the peer arm, whose base
# was a LOSSY TYPE — one flat locator list plus an exclusive role, so `listen=`
# plus `connect=` was unrepresentable rather than unimplemented — and whose
# vehicle (the peer-mesh face loop) already existed with nothing routing a static
# deploy to it. DERIVED: the departing reason re-audited to wz=9, ambiguous=0,
# and it sat in the `reached` bucket — which is why UNREACHED and NO_SYMBOL
# correctly hold while both other pins move.
# R2571 (the `storage-mgr-dynamic-volume-loading` close) — 44 -> 43. Its ONE
# named residual was disposed by BUILD: upstream carries a PER-STORAGE volume
# payload and wz's `StorageConfig` carried none, which the entry itself had
# called a SEAM rather than a missing knob — and that reading held, because
# `Volume::create_storage` already took `&StorageConfig` and no trait changed.
# DERIVED: the departing reason re-audited to wz=5, ambiguous=0, and it sat in
# the `reached` bucket — which is why UNREACHED and NO_SYMBOL correctly hold
# while both other pins move.
# R2572 (the `switchboard` close) — 43 -> 42, paid a round late by R2576, and
# the LATENESS is the finding rather than the number. Its residual was disposed
# by BUILD: the facade forwarded `switchboard` to no runtime, so a `wz`-facade
# consumer could name the feature and reach no ingress port at all. DERIVED: the
# departing reason re-audited to wz=5, ambiguous=0, and it sat in the `reached`
# bucket — which is why UNREACHED and NO_SYMBOL correctly hold while both other
# pins move.
# WHY IT WAS LATE, recorded because the cause is structural and not an oversight
# anyone could have avoided by being careful: Layer C0 is fail-fast, and at
# R2572 it died at 14s on a python-floor lint (`facade_forward_gate` imported
# `tomllib`), so this census never ran and the hosted job reported the OTHER
# defect. No local gate ran it either — R2576 measured it at 1.08s and put it in
# `.githooks/pre-push`, beside `grading_pin_ratchet`, which is the sibling
# pin gate that was already there. A pin the closing commit cannot see is a pin
# that moves a round late by construction.
#
# R2582 — 42 -> 41: `session-matching` went PARTIAL -> COMPLETE, and it was one
# of the atoms an executing test reaches, so it leaves this count with the
# population. Its three named residuals were CLOSED rather than relabelled --
# (1) refuted by an ask-removed control on BOTH routing hats, (2) a divergence
# built, repaired and witnessed against the zenoh-c reference, (3) two
# mixed-completeness legs each with a control that reds it alone. Moved in the
# same commit as the grade, which is the whole of what this pin's history above
# is about.
# R2589 — 41 -> 45, the opposite event four times over. `transport-link-tcp`,
# `-tls`, `-quic` and `-quic-datagram` went COMPLETE -> PARTIAL when
# `upstream_link_config_keys_gate.py` was widened to the keys a link CONSUMES from
# `zenoh-link-commons` and found each reading keys wz does not (`bind`, `dscp`,
# the socket buffers, inline PEM, cert-expiration close, handshake timeout, QUIC
# MTU). All four are reached by an executing test, so UNREACHED and NO_SYMBOL
# hold.
# R2593 — 45 -> 44: `transport-link-tcp` went back PARTIAL -> COMPLETE, the first
# of those four to return. Every key R2589 listed was built across R2590-R2593
# and witnessed against zenohd; it was a reached atom, so it leaves this count
# with the population, and UNREACHED and NO_SYMBOL hold.
# R2596 — 44 -> 43: `ext-pubsub-advanced-cache` went PARTIAL -> COMPLETE on its
# last clause, `replies_config`. It was a reached atom (its module's own suite
# runs under `ext-pubsub-advanced-cache`), so it leaves this count with the
# population; UNREACHED and NO_SYMBOL hold.
# R2603 — 43 -> 41: the last two of R2589's four returned together.
# `transport-link-quic` and `transport-link-quic-datagram` went PARTIAL ->
# COMPLETE when open-debt 727 closed -- wz now seeds the public WebPKI roots and
# extends them with the configured CA, as zenoh does, which was the single
# residual each reason still named. Both are reached atoms (`quic_e2e.rs` and
# `quic_datagram_e2e.rs` run under their own features), so they leave this count
# with the population; UNREACHED and NO_SYMBOL hold.
# R2609 — 41 -> 40: `transport-link-tls` went PARTIAL -> COMPLETE when its last
# two residuals were built (`close_link_on_expiration` in R2608, and
# `tls_handshake_timeout_ms` here), leaving ZERO of the 24 upstream locator
# config keys this scheme consumes unread. It is a reached atom -- `tls_pem_mtls_e2e.rs`
# runs under `transport-link-tls` -- so it leaves this count with the
# population; UNREACHED and NO_SYMBOL hold, exactly as they did for the quic
# pair one entry above.
# R2612 — 40 -> 39: `scouting-active` went PARTIAL -> COMPLETE when its last
# residual was closed BY DELIVERY, a Scout reaching an interface the kernel's
# default route does not (R2611 built the ask-side fan-out; this round witnessed
# it across a veth pair). It is a reached atom -- `scouting_glue` and
# `scouting_fanout` both run under `scouting-active` -- so it leaves this count
# with the population; UNREACHED and NO_SYMBOL hold, as for the tls and quic
# retirements above.
# R2614 — 39 -> 38: `routing-interest-pending-gc` went PARTIAL -> COMPLETE. Three
# of its four residuals were refuted at the pin (a CURRENT interest upstream is
# token-only, so two of them debited wz for a plane that never enters the path;
# the third, the missing `rejection_token`, is true about the mechanism and false
# about the debt) and the fourth was built -- an unrestricted interest is now
# answered and brokered. It is a REACHED atom, its units run under
# `routing-interest-pending-gc` in Layer C1y, so it leaves this count with the
# population; UNREACHED and NO_SYMBOL hold, as for every retirement above.
# R2616 — 38 -> 37: `declare-interest` went PARTIAL -> COMPLETE. Its LAST
# surviving residual had already been BUILT, by R2577, which did not edit this
# atom's reason -- so the grading stood stale while the code moved (open debt
# 47's shape). A bare `get_matching_status()` poll now reads a registry the
# DECLARE filled. It is a REACHED atom by a wide margin (the derivation gives 32
# owned symbols and 20 referencing tests, and its witnesses sit in the DEFAULT
# lib population rather than behind a lane), so it leaves this count with the
# population; UNREACHED and NO_SYMBOL hold, as for every retirement above.
# R2617 — 37 -> 36: `ext-pubsub-advanced-recovery` went PARTIAL -> COMPLETE.
# R2487's re-audit had left five clauses standing; three had since gone stale
# (the GET target, the dropped reply, the unbounded sequenced buffer, closed by
# R2505 / R2554 / the two capped arms) and the two that were real were built
# here -- the RecoveryConfig typestate and the heartbeat's global-pull guard, in
# that order, because upstream's guard relies on the exclusion the typestate
# provides. It is a REACHED atom (its units run in Layers C1at and C1av), so it
# leaves this count with the population; UNREACHED and NO_SYMBOL hold.
# R2619 — 36 -> 35: `ext-pubsub-advanced-publisher` went PARTIAL -> COMPLETE.
# R2618 built clause (2) and this round built (1), (3) and (4), so all four of
# R2485's survivors are answered. It is a REACHED atom (its units run in Layers
# C1aq and C1au), so it leaves this count with the population; UNREACHED and
# NO_SYMBOL hold, as for every retirement above.
# R2622 — 35 -> 34: `ext-pubsub-group-membership` went PARTIAL -> COMPLETE. Its
# two real residuals (leader election across implementations, the lease-expiry
# eviction path) are now foreign-witnessed, and the two family-wide items this
# atom had been charged with turned out to have no subject in it. It is a
# REACHED atom (its units run in Layer C1aw), so it leaves this count with the
# population; UNREACHED and NO_SYMBOL hold, as for every retirement above.
# R2626 — 34 -> 33: `time-hlc` went PARTIAL -> COMPLETE. Its last clause (the
# `drop_future_timestamp: true` arm) is built and cross-impl witnessed, which was
# the whole of what kept the tag. A REACHED atom (its units run in the node_clock
# lane and its legs in Layer E8t), so it leaves this count with the population;
# UNREACHED and NO_SYMBOL hold, as for every retirement above.
# R2627 — 33 -> 32: `access-extauth-pubkey` went PARTIAL -> COMPLETE. Both clauses
# R2434 left standing are built -- runtime add/delete of a public key (a shared
# lookup store) and PEM / PEM-file identity loading. A REACHED atom (its units run
# in the C1y extauth_pubkey guards), so it leaves this count with the population;
# UNREACHED and NO_SYMBOL hold. MEASURED with this module's own `reach_partition`
# over origin's store and this one: exactly that atom left `reached`, none joined.
# R2631 — 32 -> 31: `session-extauth` went PARTIAL -> COMPLETE. Its last clause,
# the authenticated identity, is built on both halves: a stock zenoh usrpwd
# initiator's name reaches a wz responder's session, and the ACL's new username
# axis consumes it. A REACHED atom, so it leaves this count with the population;
# UNREACHED and NO_SYMBOL hold. MEASURED with `reach_partition` over origin's
# store and this one: exactly that atom left `reached`, none joined.
# R2641 — 31 -> 30: `router-hat-router` went PARTIAL -> COMPLETE. Its last
# standing residual, the gossip trio plus AutoConnect, is built; the fourth item
# was not missing code but a FALSE cross-impl claim in `elect_router`'s doc, and
# that was withdrawn rather than witnessed. A REACHED atom (12 tests name its
# symbols), so it leaves this count with the population; UNREACHED and NO_SYMBOL
# hold. MEASURED with `reach_partition` over origin's store and this one:
# exactly that atom left `reached`, none joined.
# R2663 -- 30 -> 29: `adminspace-write` went PARTIAL -> COMPLETE. Its last named
# residual -- open debt 763, the subscriber fans still matching one-sidedly, so a
# wildcard-addressed config write decoded correctly and then reached nobody -- is
# built, and the whole-atom re-audit open debt item 15 requires was carried in
# R2662 rather than deferred. A REACHED atom (3 owned symbols, all 3 named by
# tests), so it leaves this count with the population; UNREACHED and NO_SYMBOL
# hold. MEASURED with `reach_partition` over this store and over the same store
# with ONLY this atom's reason restored to its origin body, never by diffing the
# totals: 30 -> 29, exactly that atom left `reached`, none joined.
# R2668 -- 29 -> 28: `config-mutate-runtime` went PARTIAL -> COMPLETE on the
# whole-atom re-audit open debt item 15 requires. Its residual read as "no
# json-pointer / json5 merge engine"; graded key by key on whether a RUNTIME
# change produces an OBSERVABLE difference, 42 of its 44 honoured-but-
# unappliable keys are eliminated because upstream reads them into a builder or
# a constructor and merely stores the write, 1 (`connect/endpoints`) passed and
# was built in R2667, and 1 (`mode`) is live-read into a plane no wz atom
# declares (open debt 771). A REACHED atom, so it leaves this count with the
# population; UNREACHED and NO_SYMBOL hold. MEASURED by SIMULATION before the
# write -- the atom dropped from `partial_atoms()` and `reach_partition` re-run
# over the remainder -- and the live gate then reported exactly that: 28.
# R2680 -- 25 -> 24. The atom is `rest-http-bridge`, graded COMPLETE this round
# (its adminspace_getter residual built: the bridge now reports itself as the
# `rest` plugin, with the `status/plugins/rest/{version,port}` sub-tree). A
# REACHED atom, so it leaves this count with the population; UNREACHED and
# NO_SYMBOL hold. MEASURED by RE-INSERTION rather than by diffing the totals --
# `reach_partition` run over the live population and over the same population
# with this one atom's pre-regrade reason put back: 24 against 25, and the atom
# is in the `reached` set of the second. The live gate then reported 24.
# R2686 -- 24 -> 23. The atom is `adminspace-router-linkstate`, graded COMPLETE
# by R2685 (all four residuals closed: the config leg renders per GET, a plain
# linkstate peer serves its own `linkstate/peers`, `StableGraph::map` preserves
# the DOT node ids, and the router buckets declarations by their own tier). A
# REACHED atom, so it leaves this count with the population; UNREACHED (3) and
# NO_SYMBOL (2) hold, which is what makes the whole delta attributable to it.
# MEASURED BY RE-INSERTION, and here the re-insertion is a real tree rather than
# a simulation: `origin/main` still carries this atom's pre-regrade PARTIAL
# reason, and the census run there reports 29 PARTIAL / 24 reached / 3 / 2
# against this tree's 28 / 23 / 3 / 2. One atom, one bucket, no other movement.
#
# ⚠ THE ROUND THAT MOVED THE MEASUREMENT IS NOT THE ROUND MOVING THE PIN. R2685
# never pushed, so no gate graded its tree; R2686 adopted its commits and pays
# the ratchet. The pin rule ("a pin moves in the commit that moves the
# measurement") is not weakened by that -- it is why the adopting round must
# carry the explanation forward instead of just editing a number.
#
# R2694 — 23 -> 22. The atom is `adminspace-introspection-handlers`, which went
# COMPLETE when its last two residual families were built: the publisher and
# querier legs on the peer forwarder, and the token leg on the router forwarder
# and the pure-Session host. It leaves the PARTIAL population entirely, so its
# row leaves the REACHED count with it. UNREACHED and NO_SYMBOL correctly hold —
# this atom was reached, which is the half of the census that makes the drop a
# subtraction of one known row rather than a shift between buckets.
# R2697 — 22 -> 23, and it is the previous entry run backwards: the atom is
# `session-close-ingress`, regraded COMPLETE -> PARTIAL on the owner's
# instruction of 2026-09-17 because open-debt item 761's interface decision
# widened the scope past what the COMPLETE grade covered. It ENTERS the PARTIAL
# population, so its row enters the REACHED count with it — R2679 attached lanes
# to that atom, so it arrives already reached, and UNREACHED and NO_SYMBOL hold
# at 3 and 2. All three pins in this file rise by that one atom's arrival, which
# is why this is an ADDITION rather than a shift between buckets.
# R2702 — 23 -> 22. `access-acl` RETIRES: it graded COMPLETE, so it leaves the
# PARTIAL population and takes its bucket with it. It was in `reached` (an
# executing test owned its symbols), which is why this pin falls and UNREACHED /
# NO_SYMBOL hold — a retirement removes an atom from exactly one bucket, and
# reporting which one is the whole value of these three numbers being separate.
# R2703 — 22 -> 21. `rest-sse-subscribe` RETIRES, the same shape as the entry
# above: it grades COMPLETE once the slow-consumer divergence is discharged, so
# it leaves the PARTIAL population and takes its bucket with it. It was in
# `reached` (its symbols are owned by executing tests, including the two
# backpressure witnesses this round added), which is why this pin falls while
# UNREACHED and NO_SYMBOL hold at 3 and 2. READ off the census's own FAIL line.
# R2721 — 21 -> 20. `session-close-ingress` RETIRES, which is the R2697 entry
# above run backwards a second time: residual (c) is built, so the atom grades
# COMPLETE again and leaves the PARTIAL population. It was in `reached` — the
# close witness and now the opener's own four arms are executing tests owning
# its symbols — so this pin falls while UNREACHED and NO_SYMBOL hold at 3 and 2.
# READ off the census's own FAIL line.
# R2727 — 20 -> 19. `transport-link-serial` RETIRES: `release_on_close` was its
# last residual clause, so it grades COMPLETE and leaves the PARTIAL population,
# taking its bucket with it. It was in `reached` — `serial_pty_e2e` is an
# executing integration test owning its symbols, and this round added three more
# arms to it — so this pin falls while UNREACHED and NO_SYMBOL hold at 3 and 2.
# READ off the census's own FAIL line, which printed `reached: 19 against a pin
# of 20`.
# R2734 — 19 -> 18. `router-multicast-faces` RETIRES, the same shape one atom
# later: its last standing clause was the message-kind gap, and the round built
# the only kind with an upstream effect (a group Query now reaches a local
# queryable) after measuring that the other four are declined at every entry
# point. It was in `reached` — `a_group_query_reaches_a_client_hosted_queryable`
# is an executing test owning its symbols — so this pin falls while UNREACHED
# and NO_SYMBOL hold at 3 and 2. READ off the census's own FAIL line, which
# printed `reached: 18 against a pin of 19`.
# R2742 — 18 -> 19 and UNREACHED 3 -> 2, ONE atom crossing between the two and
# nothing else moving. The atom is `runtime-zero-copy`. It was "owned but
# unreached": `crates/wz-runtime-tokio/src/zero_copy.rs` is gated on it, but the
# tests touching that gate lived under the `zero_copy::` module the C1bq lane
# filtered for, and none of them reached the symbols `atom_test_graph` resolves
# for this atom. This round added `crates/wz-runtime-tokio/src/link_rx_arena.rs`
# with five executing tests, two of which drive the production framing loop and
# a production read half through the feature-gated arena, so the graph now joins
# an executing test to the atom's own symbols.
#
# ⚠ THE PARTITION IS OVER CODE, NOT OVER THE REASON, which is worth the sentence
# because the same round also rewrote this atom's reason: `reach_partition`
# delegates to `atom_test_graph.graph()`, so the crossing is the new tests and
# the reason edit could not have caused it. MEASURED with this module's own
# `reach_partition` against the post-change store, which returned
# `{'reached': ['runtime-zero-copy']}` for the atom alone — the R2354
# discipline, applied to the half of it this file can grade in isolation.
# NO_SYMBOL holds at 2 and AMBIGUOUS at 18; the atom was in neither.
# R2745 — 19 -> 18. `adminspace-read` RETIRES: its last standing clause was the
# per-GET/per-connection gap (open-debt item 665), and the round built the
# instrument that separates them — a DIALING e2e binary holding one session
# across a permit revoke, driven by Layer E6j. It was in `reached`, so this pin
# falls while UNREACHED and NO_SYMBOL hold at 2 and 2. READ off the census's own
# FAIL line, which printed `reached: 18 against a pin of 19`.
#
# R2752 — 18 -> 17. `runtime-tokio-uring` RETIRES to COMPLETE: its last measured
# divergence from upstream was vsock, whose half could not name a descriptor
# because a blanket `impl<T> RingReadable for ReadHalf<T>` answered for it. The
# blanket is gone, vsock's own half carries the fd captured before the split, and
# the witness RAN on a real AF_VSOCK loopback socket with a control that reds it
# alone. It was in `reached` (the C1br suite names its gated code), so this pin
# falls while UNREACHED and NO_SYMBOL hold at 2 and 2. READ off the census's own
# FAIL line, `reached: 17 against a pin of 18`.
#
# R2784 — 17 -> 16. `session-unicast-accept` RETIRES to COMPLETE: the last of
# its residuals, the stateless clause, closed over R2769..R2783 as every state
# upstream's cookie struct names came to ride the cookie, and
# `cookie_carrier_gate.py` now derives that population from the struct. It was
# in `reached` (this module's `reach_partition` on its HEAD reason returned
# `{'reached': ['session-unicast-accept']}`), so this pin falls while UNREACHED
# and NO_SYMBOL hold at 2 and 2. READ off the census's own FAIL line,
# `reached: 16 against a pin of 17`.
#
# R2804 — 16 -> 15. `storage-backend-filesystem` RETIRES to COMPLETE: the
# directory IS upstream's layout with upstream's sidecar rows (R2801), a
# storage's configuration reaches the five properties and the root upstream
# derives (R2802), and the shared-directory claim is witnessed against
# upstream's own backend in both directions (Layer E16). It was in `reached`
# -- C1bg and E16 both name its gated code -- so this pin falls while UNREACHED
# and NO_SYMBOL hold at 2 and 2. READ off the census's own FAIL line,
# `reached: 15 against a pin of 16`.
#
# R2810 — 15 -> 14. `transport-link-udp` RETIRES to COMPLETE: its last residual,
# upstream's reliable variant (`udp/...?rel=1`), is reached from a locator on
# both the dial and the listen side and witnessed against a stock zenohd in
# both directions. It was in `reached` (C1ci and the udp lanes name its gated
# code), so this pin falls while UNREACHED and NO_SYMBOL hold at 2 and 2. READ
# off the census's own FAIL line, `reached: 14 against a pin of 15`.
#
# R2812 — 14 -> 13. `query-get` RETIRES to COMPLETE: the reply-keyexpr refusal
# returns to the caller as a `Result`, and a stock zenoh `z_get` reads wz's
# responder-side refusal and its `_anyke` opt-out (Layer Z). It was in
# `reached`, so this pin falls while UNREACHED and NO_SYMBOL hold at 2 and 2.
# READ off the census's own FAIL line, `reached: 13 against a pin of 14`.
#
# R2819 — 13 -> 12. `ext-pubsub-advanced-subscriber` RETIRES to COMPLETE: its
# two last residuals are built -- subscriber detection outside the recovery
# gate, and the sample-handler channel form. It was in `reached` (C1ar, C1at
# and C1av name its gated code), so this pin falls while UNREACHED and
# NO_SYMBOL hold at 2 and 2. READ off the census's own FAIL line,
# `reached: 12 against a pin of 13`.
#
# R2820 — 12 -> 11. `adminspace-config-hotreload` RETIRES to COMPLETE: its
# last residual, the notification plane for library plugins, is built and
# witnessed by a pico over the wire. It was in `reached`, so this pin falls
# while UNREACHED and NO_SYMBOL hold at 2 and 2.
# READ off the census's own FAIL line, `reached: 11 against a pin of 12`.
#
# R2845 — 11 -> 12, the first RISE in this run of pins. `transport-stats`
# RE-ENTERS as PARTIAL: a multicast transport records no counter at all, where
# upstream counts its group link and each peer on it. It re-enters in
# `reached` (C1ak names its gated code), so UNREACHED and NO_SYMBOL hold at 2
# and 2. READ off the census's own FAIL line, `reached: 12 against a pin of 11`.
#
# R2852 — 12 -> 11. `transport-stats` RETIRES to COMPLETE again: every group
# face records into the node registry it is handed (one multicast transport per
# join), and the router host hands it its registry. It was in `reached`, so this
# pin falls while UNREACHED and NO_SYMBOL hold at 2 and 2.
# READ off the census's own FAIL line, `reached: 11 against a pin of 12`.
#
# R2854 — 11 -> 10. `adminspace-metrics` RETIRES to COMPLETE: a router process
# serves its multicast group on its metrics leg (the join, witnessed in Layer
# M), and the feature-gate clause is refuted against the sibling legs of the
# same upstream handler block. It was in `reached`, so this pin falls while
# UNREACHED and NO_SYMBOL hold at 2 and 2.
# READ off the census's own FAIL line, `reached: 10 against a pin of 11`.
#
# R2860 — 10 -> 9. `adminspace-core` RETIRES to COMPLETE: a Session-hosted
# adminspace declares upstream's config/** subscriber beside its queryable,
# and the forwarder hosts' `shm` value-tracking is witnessed with a control.
# It was in `reached`, so this pin falls while UNREACHED and NO_SYMBOL hold at
# 2 and 2. READ off the census's own FAIL line, `reached: 9 against a pin of 10`.
#
# R2898 — 9 -> 8. `routing-router` RETIRES to COMPLETE: its one residual, the
# peer region routing by full link-state trees, is closed by open-debt item 751
# rule 8 (R2888 to R2897). It was in `reached`, so this pin falls while
# UNREACHED and NO_SYMBOL hold at 2 and 2. READ off the census's own FAIL
# line, `reached: 8 against a pin of 9`.
#
# R2899 — 8 -> 9. `routing-router` RETURNS to PARTIAL: R2898 graded the region
# model and missed the router's dial side, which refuses the four address-less
# endpoint shapes the pin connects over. It rejoins `reached`, UNREACHED and
# NO_SYMBOL holding at 2 and 2. READ off the census's own FAIL line,
# `reached: 9 against a pin of 8`.
#
# R2900 — 9 -> 8. `routing-router` RETIRES to COMPLETE again: its one residual,
# the mesh dial refusing the address-less endpoints, is closed by keying a dial
# target by the endpoint's identity, witnessed over unixsock against a stock
# zenohd with a red control. UNREACHED and NO_SYMBOL hold at 2 and 2. READ off
# the census's own FAIL line, `reached: 8 against a pin of 9`.
#
# R2904 — 8 -> 7. `routing-peer` RETIRES to COMPLETE: its last residual, the
# peer-to-gateway pull mode (open-debt item 828), is built across R2901-R2904
# (the gateway data and query routes, the broker's every-plane interests, and
# the finalized withhold), each witnessed against a stock zenohd, the withhold
# with a red control. UNREACHED and NO_SYMBOL hold at 2 and 2. READ off the
# census's own FAIL line, `reached: 7 against a pin of 8`.
# R2912 — 7 -> 6. `routing-routes` leaves PARTIAL for FOUNDATIONAL: its route
# cache residual is built on both mesh forwarders (R2908-R2911) and the engine
# its feature gated is retired (R2912), so the feature gates no code of its
# own. UNREACHED and NO_SYMBOL hold at 2 and 2. READ off the census's own FAIL
# line, `reached: 6 against a pin of 7`.
# R2914 — UNREACHED 2 -> 1. `platform-freertos` leaves PARTIAL for COMPLETE:
# its epoch residual is built (R2914) after the session and RNG ones (R2913).
# It was the unreached atom until R2914's crate tests named its symbols.
# REACHED and NO_SYMBOL hold at 6 and 2. READ off the census's own FAIL line,
# `unreached: 1 against a pin of 2`.
# R2916 — REACHED 6 -> 7, UNREACHED 1 -> 0, and the move is NOT evidence.
# `platform-zephyr` reads as reached because R2916 gave `wz-runtime-zephyr` a
# socket API whose METHOD names (`bind`, `peer`, `send_to`, `try_recv`,
# `acceptor`, `initiator`, `local`) and module name (`net`) also occur in other
# crates' tests; `atom_test_graph` owns a feature-exclusive crate's indented
# `pub fn`s by bare name, so any test naming `bind` anywhere "reaches" it. No
# test names a Zephyr symbol. Registered as open-debt item 831 (the same
# collision props up other atoms' reach), and the atom must not be graded on
# this reach. READ off the census's own FAIL lines, `reached: 7 against a pin
# of 6` and `unreached: 0 against a pin of 1`.
# R2918 — REACHED 7 -> 6. `platform-zephyr` leaves PARTIAL for COMPLETE (its
# RNG and epoch seams built, with crate tests that name `ZephyrClock`,
# `ZephyrEntropy` and `ZephyrEpoch` -- a reach that is real, where R2916's was a
# name collision). UNREACHED and NO_SYMBOL hold at 0 and 2. READ off the
# census's own FAIL line, `reached: 6 against a pin of 7`.
# R2972 — REACHED 6 -> 4, and PAID LATE, by two rounds that did not move it.
# R2939 re-graded `transport-qos` COMPLETE and R2945 `session-extqos`; each was
# a reached PARTIAL atom and each left the census with its grade. ATTRIBUTED by
# running this census at each commit and its parent: 6 -> 5 across R2939 and
# 5 -> 4 across R2945, UNREACHED and NO_SYMBOL holding at 0 and 2 throughout.
# The reds sat at HEAD because pre-push defers this gate to hosted CI.
# R2992 -- REACHED 4 -> 3. `api-compat-pico` leaves PARTIAL for COMPLETE: the
# session's read task, the last residual its reason named, is built and measured
# against the real libzenohpico. It was a reached PARTIAL atom (its crate tests
# and six differential files name its symbols), so it leaves the census with its
# grade. UNREACHED and NO_SYMBOL hold at 0 and 2. READ off the census's own FAIL
# line, `reached: 3 against a pin of 4`.
# R3023 -- NO_SYMBOL 2 -> 0. `platform-macos` and `platform-windows` leave PARTIAL
# for FOUNDATIONAL, and they were the two atoms this bucket held: target_os-routed
# platform identity has no cargo-feature symbol for this derivation to own, which is
# the honest record of what they were. READ off the census's own FAIL line,
# `no-symbol: 0 against a pin of 2`; `reached` and `unreached` hold at 3 and 0.
# R3124 -- REACHED 3 -> 2. `transport-shm` leaves PARTIAL for COMPLETE: a payload
# of several slices keeps them apart, the last residual its reason named, is
# built and measured against the real libzenohc. It was a reached PARTIAL atom
# (its crate tests and its interop files name its symbols), so it leaves the
# census with its grade. UNREACHED and NO_SYMBOL hold at 0 and 0. READ off the
# census's own FAIL line, `reached: 2 against a pin of 3`.
# R3147 -- REACHED 2 -> 1. `api-compat-c` leaves PARTIAL for COMPLETE: a listener
# bound to the unspecified address on a Windows host is advertised at the addresses
# of that host's own adapter table, the last residual its reason named, and it is
# read on a real Windows runner. It was a reached PARTIAL atom (its crate tests and
# its differential files name its symbols), so it leaves the census with its grade.
# `runtime-zero-copy` is the one PARTIAL atom left. UNREACHED and NO_SYMBOL hold at
# 0 and 0. READ off the census's own FAIL line, `reached: 1 against a pin of 2`.
# R3305 -- REACHED 1 -> 0. `runtime-zero-copy` leaves PARTIAL for COMPLETE, the
# last PARTIAL atom: the transmit half, the writer queue, the batching stage and
# the receive side are built and witnessed, and the two pool images ran on the
# T2G kit. It was a reached PARTIAL atom, so it leaves the census with its
# grade and the census is empty by design (`partial_atoms()` now admits the
# empty set when COMPLETE atoms prove the reader reads grades). UNREACHED and
# NO_SYMBOL hold at 0 and 0. READ off the census's own FAIL line, `reached: 0
# against a pin of 1`.
# R3450 -- REACHED 0 -> 1, an ARRIVAL. `session-close-ingress` is regraded
# COMPLETE -> PARTIAL on the owner's ruling of 2026-10-23 (Round 3450): the
# session lifecycle decision widened the scope of its verbs past what COMPLETE
# covered, the R2697 move again. It arrives already reached (its crate tests name
# its symbols), so UNREACHED and NO_SYMBOL hold at 0 and 0. READ off the
# census's own FAIL line, `reached: 1 against a pin of 0`.
# R3483 -- REACHED 1 -> 2, an ARRIVAL, and WZ_CITATIONS 20 -> 21. `api-compat-rust` leaves
# `reserved` for `active` and PARTIAL with its first slice (`zenoh-result`, the first crate
# of the zenoh family), and arrives already reached: its reason's one test citation names
# `an_upstream_crates_error_is_the_zerror_of_the_patched_crate`, which a lane runs (Layer E18).
# UNREACHED and NO_SYMBOL hold at 0 and 0. READ off the census's own FAIL line, `reached: 2
# against a pin of 1` and `wz citations: 21 against a pin of 20`.
# R3494 -- WZ_CITATIONS 21 -> 22. `api-compat-rust`'s reason gained one resolvable wz citation, the
# differential test that holds the key expression language to upstream's
# (`conformance/differential/tests/zenoh_keyexpr.rs`). REACHED, UNREACHED and NO_SYMBOL hold at
# 2, 0 and 0, and AMBIGUOUS does not move. READ off the census's own FAIL line, `wz citations:
# 22 against a pin of 21`.
# R3840 -- REACHED 2 -> 3, an ARRIVAL. `routing-interest-pending-gc` is regraded COMPLETE ->
# PARTIAL when the single-net peer forwarder is retired and its interest broker moves to the
# region-hat forwarder (item 751 step 7): the grade follows the residual its reason now names,
# the finalized-key rule the new forwarder's data route has not been given. It arrives already
# reached (the Layer E6 test `wz_peer_interest_pending_gc_pico_interop` names its symbols), so
# UNREACHED and NO_SYMBOL hold at 0 and 0. The retiring commit did not move this pin, and this
# census is deferred to hosted CI. READ off the census's own FAIL line, `reached: 3 against a
# pin of 2`, and attributed by `routing-interest-pending-gc` being the one PARTIAL atom outside
# the two (`api-compat-rust`, `session-close-ingress`) the pin already counted.
# R3852 -- REACHED 3 -> 2, a RETIREMENT of the arrival above. `routing-interest-pending-gc` is
# regraded PARTIAL -> COMPLETE when the finalized-key rule (R2904), and the default send to a
# gateway it qualifies (R2901 data, R2902 queries), are ported to the region-hat forwarder. It
# leaves the PARTIAL set, so the atoms the pin counted before the retirement are the two again
# (`api-compat-rust`, `session-close-ingress`). UNREACHED and NO_SYMBOL hold at 0 and 0.
# R4699 -- REACHED 2 -> 1, a RETIREMENT, and PAID LATE. `api-compat-rust` is regraded PARTIAL ->
# COMPLETE when the shared-memory arm lands, and leaves the PARTIAL set, so the one atom the pin
# counts is `session-close-ingress`. UNREACHED and NO_SYMBOL hold at 0 and 0. The regrading round
# did not move this pin (pre-push defers this census to hosted CI). READ off the census's own
# FAIL line, `reached: 1 against a pin of 2`.
# The D16-D18 regrade -- REACHED 1 -> 0, a RETIREMENT. `session-close-ingress` is regraded PARTIAL -> COMPLETE when
# rulings D16 to D18 pay its residues (one reference monitor, the sealed commander, the passive hold
# on the shipped Zephyr image), and the PARTIAL set is empty. UNREACHED and NO_SYMBOL hold at 0 and
# 0. READ off the census's own FAIL line, `reached: 0 against a pin of 1`.
PIN_REACHED = 0
PIN_UNREACHED = 0
PIN_NO_SYMBOL = 0
# R2534 — 346 -> 347. The atom is `adminspace-metrics` and the citation is the
# one R2533 added to its reason when the owner declined a gzip dependency: the
# reason now names `wz-admin/src/adminspace.rs` (the core's until the server-layer
# split, step 7) as the file holding
# `metrics_encoding_never_claims_a_content_encoding`, the guard that keeps the
# encoding string from ever claiming a content-encoding wz cannot produce.
# A declined feature is recorded as a DIVERGENCE rather than a gap, and a
# divergence that names its guard is one a reader can check — which is exactly
# the kind of citation this ratchet counts.
#
# R2541 (open-debt item 720) — 347 -> 330 and 73 -> 71. Same event as the
# reached pin above: `session-unicast-open` completing removed the 17 wz and 2
# ambiguous citations its reason held at R2538. No surviving atom's citations
# moved, which is why the arithmetic closes exactly rather than approximately.
#
# R2544b — 330 -> 324, the six wz citations `liveliness-token`'s reason held
# while it was PARTIAL. AMBIGUOUS does NOT move: that atom held none, which the
# same re-audit says, so leaving 71 alone is a measurement rather than an
# omission.
#
# R2547 — 313 -> 315, and this one moves in the RISING direction, which is the
# ratchet doing what it exists for rather than an atom leaving. `transport-link-
# vsock` stayed PARTIAL and its reason gained two resolvable wz anchors while
# recording that its coverage residual is stale: `link_interfaces.rs` and
# `locator.rs`, named as two of the four axes its pin audit still owes. Derived
# by running `citation_audit` over the ADDENDUM ALONE -- wz=2, ambiguous=0 --
# so the rise is accounted for exactly and AMBIGUOUS correctly does not move.
#
# R2546 — 324 -> 313 and 71 -> 67. Same event as the reached pin above:
# `attachment-bytes` completing removed the 11 wz and 4 ambiguous citations its
# reason held at HEAD. AMBIGUOUS DOES move this time, unlike R2544b's, and the
# difference is a measurement rather than a habit — that reason cited four
# upstream paths whose basename also exists under `crates/`, which is what
# ambiguity means here.
# R2548 — 315 -> 309 and 67 -> 66, and this move has TWO terms rather than one,
# which is why it is written out: `transport-link-vsock` completing removed the
# wz=7 / ambiguous=1 its reason held, and the SAME round registered a sibling
# residual on `transport-link-serial` whose addendum adds wz=1 / ambiguous=0.
# Net -6 and -1, each half measured by running `citation_audit` over that text
# alone rather than inferred from the totals.
# R2550 — 309 -> 315, the RISING direction again and for the healthiest reason
# this ratchet has: `ext-pubsub-advanced-history` stayed PARTIAL and its reason
# gained six resolvable wz anchors while a pin-1.10.1 sweep recorded which of its
# clauses are stale, which axis is clean, and where the surviving build starts.
# Derived by auditing the ADDENDUM ALONE -- wz=6, ambiguous=0 -- so AMBIGUOUS
# correctly does not move and the rise is accounted for exactly.
# R2553 — 315 -> 326, the rising direction for the same healthy reason R2550
# gave, one round on: the `uhlc` late-publisher shape was BUILT, so
# `ext-pubsub-advanced-history` gained anchors on the code that now exists (the
# trigger, the GET, the reply-routing enum, the two witnesses) and
# `ext-pubsub-advanced-subscriber` gained two on the retention residual the
# build measured. Derived by auditing the TWO ADDENDA ALONE -- hist wz=9 /
# ambiguous=0, sub wz=2 / ambiguous=0 -- which is why AMBIGUOUS correctly does
# not move and 315 + 11 lands exactly on the 326 the census measures.
# R2555 -- 326 -> 303, and this fall is the ONE direction that needs no
# apology: `ext-pubsub-advanced-history` reached COMPLETE, so its reason LEFT
# this population, which is PARTIAL reasons only. Derived by auditing the
# departing text alone -- wz=23, ambiguous=0 -- so 326 - 23 = 303 exactly, and
# AMBIGUOUS correctly holds at 66. ⚠ The count this pin tracks is a property of
# how much is still OPEN, so an atom closing must lower it; a round that closed
# an atom and left this pin up would be claiming residue it no longer has.
# R2556 -- 303 -> 307. `ext-pubsub-advanced-cache` stays PARTIAL (so it stays in
# this population) and its reason gained four resolvable wz anchors: the new
# completeness witness, and the three that NAME the blocker on its surviving
# clause -- `response_sink.rs`'s signature, `response_build.rs`'s extension
# rule, and the push path that has the QoS this reply path lacks. Derived by
# auditing the ADDENDUM ALONE -- wz=4, ambiguous=0 -- so AMBIGUOUS correctly
# holds and 303 + 4 lands exactly on the 307 the census measures.
# R2557 -- 307 -> 293 and AMBIGUOUS 66 -> 56, both falling for the healthy
# reason: `query-consolidation` reached COMPLETE and left this PARTIAL-only
# population, taking its reason's citations with it. Derived by auditing the
# DEPARTING text alone -- wz=14, ambiguous=10 -- so 307 - 14 = 293 and
# 66 - 10 = 56, exactly. ⚠ This is the first close in this stretch whose reason
# carried AMBIGUOUS citations, which is why that pin moves here where R2555's
# and R2556's left it alone.
# R2558 -- 293 -> 300. `ext-pubsub-sample-miss-detection` STAYS PARTIAL (so it
# stays in this population) and its reason gained seven resolvable wz anchors:
# the coercion site and its witness, the congestion decision and its pair, the
# `heartbeat_sporadic` field, and the two sites that restate clause (3) on this
# tree's architecture. Derived by auditing the ADDENDUM ALONE -- wz=7,
# ambiguous=0 -- so AMBIGUOUS correctly holds and 293 + 7 lands on the measured
# 300.
# R2559 -- 300 -> 285. The same atom now reaches COMPLETE and LEAVES this
# PARTIAL-only population, so its whole reason goes with it, the addendum this
# round wrote included -- a citation added and departed in one commit was never
# counted. DERIVED by re-auditing the DEPARTING text through this file's own
# `citation_audit` rather than by subtracting the two totals: wz=15,
# ambiguous=0, so 300 - 15 = 285 and AMBIGUOUS correctly holds at 56.
# R2562 -- 285 -> 275. `session-multicast` reaches COMPLETE and LEAVES this
# PARTIAL-only population, so its whole reason goes with it. DERIVED by
# re-auditing the DEPARTING text through this file's own `citation_audit` rather
# than by subtracting totals: the PRE-round reason reads wz=10, ambiguous=0, so
# 285 - 10 = 275 and AMBIGUOUS correctly holds at 56.
#
# ⚠ AUDIT THE PRE-ROUND TEXT, NOT THE TEXT NOW IN THE STORE, and this round is
# the demonstration rather than a caution: the reason as it stands audits to
# wz=11, because R2562's own correction cites the interop test it added. Using
# that number gives 274 and disagrees with the measured 275 by one. The extra
# citation was ADDED and DEPARTED in the same commit and was therefore never
# counted -- exactly what R2559 recorded one pin-move above. The one-count
# mismatch is the tell; it is arithmetic, not judgement, which is why it is
# catchable.
#
# R2564 — 275 -> 271, four citations, as `routing-token-tables` left the PARTIAL
# corpus. DERIVED by running THIS module's own `citation_audit` over that atom
# alone against the PRE-round text: (wz 4, ambiguous 0), so 275 - 4 = 271 and
# AMBIGUOUS correctly holds at 56. ⚠ The derivation is not optional here and a
# hand grep got it WRONG: counting distinct `crates/...` paths in that reason
# returns 1, because the audit counts citation TOKENS (path @ needle pairs), not
# unique files. The one-count-style mismatch the note above calls a tell showed
# up as a four-count one, and the fix was the same — use the module's function,
# not a regex written to look like it.
#
# R2566 — 271 -> 272, ONE citation, and it RISES rather than falls: unlike the
# eight moves above, no atom left the PARTIAL corpus. `access-extauth-usrpwd`
# stays PARTIAL (two of its three residuals are untouched) and gained a citation
# in an appended correction -- `session_actions.rs` @ the `peer_auth_id` slot the
# round created. DERIVED by running THIS module's own `citation_audit` over that
# atom alone, before and after: (wz 5, ambiguous 0) -> (wz 6, ambiguous 0), so
# 271 + 1 = 272 and AMBIGUOUS correctly holds at 56.
#
# R2567 — 272 -> 266, SIX citations, as `access-extauth-usrpwd` left the PARTIAL
# corpus. DERIVED by running THIS module's own `citation_audit` over that atom
# alone against the PRE-round text: (wz 6, ambiguous 0), so 272 - 6 = 266 and
# AMBIGUOUS correctly holds at 56. Not counted by grep — R2564 recorded that a
# hand count gets this wrong, because the audit counts citation TOKENS rather
# than unique files.
#
# R2570 — 266 -> 257, NINE citations, as `scouting-static` left the PARTIAL
# corpus. DERIVED by running THIS module's own `citation_audit` over that atom
# alone against the PRE-round text: (wz 9, ambiguous 0), so 266 - 9 = 257 and
# AMBIGUOUS correctly holds at 56. Not counted by grep — R2564's note above
# applies unchanged, and this round is a second witness for it: the same
# pre-round reason also carries 18 citations the audit reads as UPSTREAM and
# leaves unjudged, which a grep over the reason would have folded into the wz
# count and overshot the delta by exactly those 18.
#
# R2571 — 257 -> 252, FIVE citations, as `storage-mgr-dynamic-volume-loading`
# left the PARTIAL corpus. DERIVED by running THIS module's own `citation_audit`
# over that atom alone against the PRE-round text: (wz 5, ambiguous 0), so
# 257 - 5 = 252 and AMBIGUOUS correctly holds at 56. Not counted by grep —
# R2564's note above applies, and the same pre-round reason carries 8 citations
# the audit reads as UPSTREAM and leaves unjudged, which a grep would have
# folded into the wz count and overshot by exactly those 8.
#
# R2572 + R2573 — 252 -> 250, paid together by R2576, and this is the first
# entry that is a NET of three effects rather than one atom leaving. Netting is
# what the earlier entries warn against, so each effect was measured on its own
# by holding one input fixed and moving the other:
#   -5  `switchboard` leaves the PARTIAL corpus (R2572). THIS module's own
#       `citation_audit` over that atom alone against the PRE-round text:
#       (wz 5, ambiguous 0).
#   +3  `storage-backend-filesystem` STAYS PARTIAL and its reason GAINED three
#       citations (R2573). Same instrument over that atom alone, before and
#       after: (wz 2, ambiguous 0) -> (wz 5, ambiguous 0).
#   +1  of those three resolves only because R2573 also CREATED the file it
#       cites. Measured by holding the reasons fixed and swapping the TRACKED
#       LIST: 249 against the old list, 250 against the new. It is already
#       inside the +3 above, so it is NOT added twice — it is named because it
#       is the second input this audit has and the only entry so far to move it.
# 252 - 5 + 3 = 250 and AMBIGUOUS correctly holds at 56.
# THE +1 IS THE REUSABLE PART: a citation this audit reads as UPSTREAM becomes a
# wz citation the day a tracked file ENDS WITH the cited path, so a commit that
# adds a file can move this count without touching a single reason. A reason
# written to cite a file the same round creates is the ordinary way that
# happens, and it is correct — but it means "did any reason change?" is the
# wrong question to ask of a moved count.
#
# R2576 (the `session-matching` correction) — 250 -> 256, SIX citations, and it
# RISES because no atom left the corpus: `session-matching` stays PARTIAL and its
# reason gained an entry recording that the FOURTH of its four witness gaps is
# closed by a foreign witness, while the other three stand. DERIVED by running
# THIS module's own `citation_audit` over that atom alone, before and after:
# (wz 13, ambiguous 11) -> (wz 19, ambiguous 11), so 250 + 6 = 256 and AMBIGUOUS
# correctly holds at 56.
# AMBIGUOUS HELD ONLY ON THE SECOND ATTEMPT, which is worth recording because the
# first attempt is the ordinary way to write prose: the correction referred to a
# file by its BARE name (`publisher.rs`), which two tracked files end with, so
# the audit counted it as ambiguous and 56 -> 57. A bare filename in a residual
# is a citation a reader cannot follow either. Repointed to the full path, which
# is why this entry moves one pin rather than two.
# ⚠ THIS IS THE FIRST PIN THIS TREE PAID AT PUSH TIME RATHER THAN TWO ROUNDS
# LATER. The same round put this census into `.githooks/pre-push` gate 2z, and
# the gate caught its own author's next store mutation within the minute.
#
# R2577 (the `session-matching` first-residual BUILD) — 256 -> 258, TWO
# citations, and it rises for the same reason R2576's did: no atom left the
# corpus. The reason gained an entry recording that the clause "a bare
# `get_matching_status()` poll registers no interest" is now FALSE -- a
# publisher and a querier each take a refcounted Interest at declare -- and
# naming the two residuals that survive. DERIVED by running THIS module's own
# `citation_audit` over that atom alone, before and after: (wz 19,
# ambiguous 11) -> (wz 21, ambiguous 11), so 256 + 2 = 258 and AMBIGUOUS
# correctly holds at 56.
# ⚠ FIVE of that entry's new citations are UPSTREAM (33 -> 38) and are counted
# in neither pin: they name zenoh and zenoh-pico files this tree holds no
# oracle for. A reader comparing "citations added" against this delta would
# otherwise find seven where the pin moved by two.
#
# R2582 — 258 -> 237 and 56 -> 45, and for the OPPOSITE reason to the two rises
# above: an atom LEFT the corpus. `session-matching` went PARTIAL -> COMPLETE,
# and a COMPLETE atom's reason is outside the population by construction, so
# every citation it carried leaves with it. DERIVED, not read off the diff: the
# R2577 entry directly above measured this atom alone with `citation_audit` at
# (wz 21, ambiguous 11), so 258 - 21 = 237 and 56 - 11 = 45, which is exactly
# what the census now reports. The CORRECTION clause appended to that reason in
# the same mutation adds no `.rs` / `.c` / `.h` citation, so it moves neither
# number -- checked, because a new clause that DID cite a wz file would have made
# these deltas smaller and still looked plausible.
#
# R2584 — 237 -> 238, a RISE with no atom leaving. `transport-link-udp` stays
# PARTIAL, and the R2584 clause appended to its reason names exactly one wz
# file, the demo's `args.rs`, where the scouting address silently falls back to
# the default group for an IPv6 value. That citation is the whole delta. The same
# clause cites the upstream `multicast.rs` three times, and those land in the
# upstream bucket this census does not judge, so AMBIGUOUS holds at 45.
# (R2587 corrected that clause's claim: a v6 scouting address is REFUSED at the
# argv and config boundaries, so `args.rs`'s fallback is unreachable from operator
# input. The citation, and so the count, are unchanged.)
#
# R2589 — 238 -> 252 and 45 -> 48, from four atoms ENTERING the corpus (see
# PIN_REACHED). DERIVED with `citation_audit` over each re-graded reason alone:
# tcp (wz 1, ambiguous 1), tls (4, 0), quic (5, 2), quic-datagram (4, 0), summing
# to exactly +14 and +3. The R2589 clause appended to each cites no `.rs` / `.c` /
# `.h` file, so every one of those citations came from the reasons' existing text.
#
# R2590 — 252 -> 267, a RISE with no atom entering or leaving: the five link atoms
# stay PARTIAL and each gains a clause recording the `bind` / `dscp` build. DERIVED
# with `citation_audit` over each reason before and after the clause: tcp, tls,
# udp, quic and quic-datagram each +3 wz and +0 ambiguous, summing to exactly +15
# and +0. Two of each three are the shared seam (`locator.rs`, `link_socket.rs`);
# the third is the wire witness for four atoms and `quic_pipeline.rs` for
# quic-datagram, which that witness does not drive. udp's clause also cites the
# upstream `multicast.rs` once, which lands in the unjudged upstream bucket.
#
# R2591 — 267 -> 271, again with no atom entering or leaving. DERIVED with
# `citation_audit` per reason, before and after the R2591 clause: tcp +3 wz
# (`locator.rs`, `link_socket.rs`, the witness file) and tls +1 (the witness file
# alone; its clause names the seam without a path), +0 ambiguous. tcp's clause also
# cites the upstream `utils.rs` once, in the unjudged upstream bucket.
#
# R2592 — 271 -> 275, no atom entering or leaving. DERIVED with `citation_audit`
# per reason, before and after the R2592 clause: tcp +2 and tls +2 wz (the one
# clause both carry cites `link_socket.rs` and the witness file), +0 ambiguous.
#
# R2593 — 275 -> 268 and 48 -> 47, an atom LEAVING and another gaining. DERIVED
# with `citation_audit` per reason: `transport-link-tcp` went COMPLETE, so its
# whole pre-round reason leaves the population at (wz 9, ambiguous 1); tls's
# R2593 clause adds +2 wz (`zenoh_config.rs`, `args.rs`). 275 - 9 + 2 = 268 and
# 48 - 1 = 47, exactly what the census reports. The needle both reasons carried
# for `fn node_args` was corrected in place to its new signature, which moves no
# count.
#
# R2594 — 268 -> 273, no atom entering or leaving. DERIVED with `citation_audit`
# on `ext-pubsub-advanced-cache`'s reason, before and after the R2594 clause:
# wz 12 -> 17 (`declare_ext_qos.rs`, `query_sink.rs`, `response_build.rs`, the
# differential witness, `query.rs`), ambiguous 0 -> 0. The clause's five upstream
# anchors land in the unjudged upstream bucket (11 -> 16).
#
# R2595 — 273 -> 275, no atom entering or leaving. DERIVED the same way on the
# same atom's reason, before and after the R2595 clause: wz 17 -> 19
# (`response_final_build.rs`, `linkstate_pending.rs`), ambiguous 0 -> 0, with
# its one upstream anchor in the unjudged bucket (16 -> 17).
#
# R2596 — 275 -> 256, an atom LEAVING. `ext-pubsub-advanced-cache` went
# COMPLETE, so its whole reason leaves the PARTIAL population at (wz 19,
# ambiguous 0) — the count the per-atom `citation_audit` reported for the
# pre-round reason. 275 - 19 = 256, exactly what the census measures.
#
# R2599 — 256 -> 264, no atom entering or leaving. The round that MOVED the
# measurement is not the round paying for it: R2598 rewrote both quic reasons
# and left the pin where it stood, so the ratchet surfaced at the next push's
# gate 2z instead of in its own commit. That is the landing cost this block
# exists to make payable rather than a defect in the reasons. DERIVED with
# THIS module's own `citation_audit` per atom, against the pre-round store
# read out of `origin/main`: `transport-link-quic` wz 8 -> 12 and
# `transport-link-quic-datagram` wz 7 -> 11. Each gained the same four files
# R2598 built against -- `link_socket.rs`, `quic_pipeline.rs`, `locator.rs`
# and the `quic_datagram_e2e.rs` witness -- so 256 + 4 + 4 = 264, exactly
# what the census measures. AMBIGUOUS holds at 47 and the unjudged upstream
# bucket at 399, both unmoved, which is why only this pin moves here.
#
# R2599 — 264 -> 272, no atom entering or leaving, and this time the round that
# moved the measurement is the one paying for it. DERIVED with THIS module's own
# `citation_audit` per atom, before and after the R2599 clause:
# `transport-link-quic` wz 12 -> 16 and `transport-link-quic-datagram` wz 11 ->
# 15, each gaining the four wz files the locator TLS-material seam is built from
# -- `locator.rs`, `tls_config.rs`, `session_open.rs` and the `quic_e2e.rs`
# witness -- so 264 + 4 + 4 = 272, exactly what the census measures. AMBIGUOUS
# holds at 47. The unjudged upstream bucket rises 399 -> 407 (four anchors per
# clause: the zenoh-config `TLSConf` field, the base64 precedence arm, the
# config inspector and the `x509_parser` import naming the residual), which this
# gate does not pin and R2215 records as unjudgeable here.
#
# R2600 — 272 -> 279, no atom entering or leaving. DERIVED with THIS module's own
# `citation_audit` per atom, before and after the R2600 clauses:
# `transport-link-quic` wz 16 -> 19, `transport-link-quic-datagram` wz 15 -> 18
# (each gaining `quic_pipeline.rs` and the two `quic_e2e.rs` witnesses), and
# `transport-link-tls` wz 12 -> 13 (the shared `locator.rs` parser its own clause
# names as the source of an over-credit). 272 + 3 + 3 + 1 = 279, exactly what the
# census measures. AMBIGUOUS holds at 47. The unjudged upstream bucket rises
# 407 -> 415, which this gate does not pin.
#
# ⚠ THE TLS ENTRY IS THE ONE TO READ TWICE. Its citation rose because R2600
# recorded that `upstream_link_config_keys_gate` OVER-CREDITS that scheme: the
# shared locator parser declares consts the `Proto::Tls` arms never read. The
# count moving is a record of a defect being written down, not of work done.
# R2603 — 279 -> 242 and AMBIGUOUS 47 -> 45, two atoms LEAVING the population
# rather than a clause being added. `transport-link-quic` and
# `transport-link-quic-datagram` went PARTIAL -> COMPLETE (open-debt 727), and a
# COMPLETE atom is not graded here, so each takes its whole citation set with it.
# DERIVED with THIS module's own `citation_audit` against the reasons as they
# stood BEFORE the retag: `transport-link-quic` wz 19 / ambiguous 2 and
# `transport-link-quic-datagram` wz 18 / ambiguous 0, so 279 - 19 - 18 = 242 and
# 47 - 2 - 0 = 45, exactly what the census measures.
# ⚠ BOTH ambiguous citations were the quic atom's; the datagram one had none.
# The R2600 entry above credits each with the same gains, which makes it easy to
# assume they leave symmetrically -- they do not, and the derivation is what
# says so rather than the symmetry.
# R2607 — 242 -> 247, AMBIGUOUS unchanged at 45. One atom GAINING a clause, the
# opposite shape to the entry above: `transport-link-tls` stays PARTIAL and so
# stays in the population, and its reason grew the record of R2606's inline-PEM
# build plus R2607's correction to the walk-divergence claim.
# DERIVED with THIS module's own `citation_audit`, run over that atom's reason
# before and after the rewrite: wz 13 -> 18, ambiguous 0 -> 0. So 242 + 5 = 247
# and 45 + 0 = 45, which is exactly what the census measures.
# ⚠ The gain is FIVE wz citations and ONE upstream (6 -> 7). Only the wz half is
# pinned here -- upstream citations are read and NOT judged by this axis
# (R2215) -- so a rewrite that adds upstream anchors alone moves neither number,
# and reading the totals as "citations added" would overcount by that one.
# R2609 — 247 -> 229, AMBIGUOUS unchanged at 45. `transport-link-tls` went
# PARTIAL -> COMPLETE, and a COMPLETE atom is not graded here, so it takes its
# whole citation set with it.
# DERIVED with THIS module's own `citation_audit`, and the derivation has TWO
# terms rather than one, which is why a first pass of it was wrong: the round
# that retires the atom also EDITED its reason, so the set leaving is not the
# set the old pin counted. That reason went 18 -> 22 wz citations when R2609
# recorded the two builds, and then all 22 left. 247 + 4 - 22 = 229, which is
# exactly what the census measures; 247 - 22 = 225 is the answer that forgets
# the round's own additions, and it does not reconcile.
# ⚠ AMBIGUOUS does not move: this atom's reason carried none, so the 45 that
# remain are other atoms'. The two numbers are not expected to fall together --
# R2603 recorded the same asymmetry for the quic pair.
# R2610 — 229 -> 233, AMBIGUOUS unchanged at 45. The R2607 shape rather than
# the R2609 one: `scouting-active` stays PARTIAL and so stays in the population,
# and its reason grew this round's record — the residual it closed, the
# exit-on-first defect the re-audit found, and the interface-fan-out residual
# that keeps the tag where it is.
# DERIVED with THIS module's own `citation_audit`, run over that atom's reason
# before and after the append: wz 0 -> 4, ambiguous 0 -> 0. So 229 + 4 = 233 and
# 45 + 0 = 45, which is exactly what the census measures.
# ⚠ THE SAME REASON GAINED FOUR UPSTREAM CITATIONS TOO (12 -> 16) and none of
# them is in this number, for the R2607 reason: upstream citations are read and
# NOT judged by this axis (R2215). An atom whose round adds only upstream
# anchors moves this pin by zero.
# R2611 — 233 -> 236, AMBIGUOUS unchanged at 45. `scouting-active` again: it
# stays PARTIAL, so it stays in the population, and its reason grew the record of
# the ask-side fan-out this round built and of the delivery leg that keeps the
# tag where it is.
# DERIVED with THIS module's own `citation_audit` over that atom's reason before
# and after the append: wz 4 -> 7, ambiguous 0 -> 0. So 233 + 3 = 236.
# ⚠ THE DERIVATION IS SENSITIVE TO WHAT IS STAGED, which cost a first pass here.
# A citation resolves against `git ls-files`, so a clause naming a file the SAME
# round adds reads as upstream-and-unjudged until that file is tracked: the same
# reason measured wz 4 -> 6 before `git add` and 4 -> 7 after. Stage the round's
# new sources BEFORE deriving this number, or it lands two low and the next
# round pays for it.
# R2612 — 236 -> 229, AMBIGUOUS unchanged at 45. The R2609 shape, not the R2611
# one: `scouting-active` went PARTIAL -> COMPLETE, and a COMPLETE atom is not
# graded here, so it takes its whole citation set with it.
# DERIVED with THIS module's own `citation_audit`, and with the R2609 correction
# applied rather than rediscovered — the round that retires an atom also EDITS
# its reason, so the set leaving is not the set the old pin counted. This reason
# went wz 7 -> 9 when R2612 recorded the delivery leg, and then all 9 left:
# 236 + 2 - 9 = 229, which is exactly what the census measures. 236 - 7 = 229
# arrives at the same number by luck, not by derivation, because the two terms
# happen to cancel; do not read it as the shorter form working.
# ⚠ AMBIGUOUS does not move: this atom's reason carried none.
# R2614 — 229 -> 228, AMBIGUOUS unchanged at 45. The same retirement shape:
# `routing-interest-pending-gc` went PARTIAL -> COMPLETE and takes its citation
# set with it.
# DERIVED with THIS module's own `citation_audit` over that atom's reason before
# and after this round's append, with the R2609 correction applied rather than
# rediscovered: wz 1 -> 1 (the append adds FIVE upstream citations, 4 -> 9, and
# not one wz path), so the round contributes 0 and the atom removes 1.
# 229 + 0 - 1 = 228, which is what the census measures.
# ⚠ THE ADDED CITATIONS ARE ALL UPSTREAM, and that is the whole reason this
# delta is 1 rather than the larger number the append's size suggests. A round
# whose correction argues FROM the pin cites the pin, and upstream paths are
# read as unjudged here by construction (R2215) -- so a long correction can move
# this count by nothing at all. Measure it; do not size it by the diff.
# R2616 — 228 -> 223, AMBIGUOUS unchanged at 45. The same retirement shape:
# `declare-interest` went PARTIAL -> COMPLETE and takes its citation set with it.
# DERIVED with THIS module's own `citation_audit` over that atom's reason before
# and after this round's append, with the R2609 correction applied rather than
# rediscovered: wz 5 -> 7 (the correction cites two wz paths, the publisher and
# querier declare sites), so the round contributes 2 and the atom removes 7.
# 228 + 2 - 7 = 223, which is what the census measures.
# ⚠ 228 - 5 = 223 ARRIVES AT THE SAME NUMBER BY LUCK, exactly as R2612 recorded
# for its own retirement: the two terms happen to cancel again. Do not read that
# as the shorter form working -- it is the third round in a row where it would
# have agreed by coincidence, which is precisely what makes it untrustworthy.
# R2617 — 223 -> 211, and THE AMBIGUOUS PIN MOVES TOO, which the notes above
# say repeatedly that it does not. `ext-pubsub-advanced-recovery` retires and
# takes its whole citation set with it, and that set happened to include exactly
# one ambiguous occurrence -- so the usual "the additions are all rooted, the
# ambiguous pin is untouched" reasoning does not apply to a RETIREMENT, which
# removes whatever the atom held rather than adding rooted ones.
# DERIVED with this module's own `citation_audit` over that reason before and
# after the append: wz 12 -> 12 and ambiguous 1 -> 1 (all four citations the
# correction adds are UPSTREAM paths, 5 -> 9), so the round contributes 0 and
# the atom removes 12 wz and 1 ambiguous. 223 + 0 - 12 = 211 and 45 - 1 = 44,
# which is what the census measures on both axes.
# R2618 — 211 -> 212, and this one RISES where the last three fell, because no
# atom retired: `ext-pubsub-advanced-publisher` stays PARTIAL (clause (2) built,
# three clauses open, item 15's rule), so it is still graded and the correction's
# citations are ADDED to the population rather than leaving with it. The append
# names exactly one wz path -- the sibling pin that establishes an absent qos
# already MEANS the defaults -- so 211 + 1 = 212. AMBIGUOUS is untouched: that
# citation is rooted and unambiguous.
# R2619 — 212 -> 203. A retirement again, so the count FALLS where R2618's rose:
# the atom is no longer graded and takes its whole citation set with it.
# DERIVED with this module's own `citation_audit` over that reason before and
# after the append, the R2609 correction applied rather than rediscovered: wz
# 9 -> 10 (the correction cites one wz path, the wrapped-publisher field), so the
# round contributes 1 and the atom removes 10. 212 + 1 - 10 = 203, which is what
# the census measures.
# ⚠ AMBIGUOUS does NOT move this time, unlike R2617's retirement: that atom's
# reason happened to hold one ambiguous occurrence and this one holds none. The
# rule is not "retirements move it" but "a retirement removes whatever the atom
# held" — measure it, do not infer it from the previous retirement.
# R2621 — 203 -> 204, RISING because no atom retired: `ext-pubsub-advanced-
# subscriber` stays PARTIAL (its retention clause is built, the handler /
# background surface is not), so it is still graded and the correction's one wz
# citation — the sweep itself — is ADDED to the population. 203 + 1 = 204.
# AMBIGUOUS is untouched: that citation is rooted and unambiguous.
# R2622 — 204 -> 198, FALLING because an atom RETIRED: `ext-pubsub-group-
# membership` re-graded PARTIAL -> COMPLETE, so its whole reason leaves the
# graded population and takes its six resolving wz citations with it. Nothing is
# added in the other direction: this round rewrote no OTHER partial atom's
# reason, and the new citations it wrote went into the retiring atom's own text,
# which is no longer read here. 204 - 6 = 198. AMBIGUOUS holds at 44 -- none of
# the six was one of the ambiguous ones.
# R2623 — 198 -> 200, RISING because no atom retired: `time-hlc` stays PARTIAL
# (its auto-stamp residual is closed and two impossibility premises refuted, but
# the absorb branch's cross-impl witness is still unbuilt), so it is still graded
# and the correction's two wz citations are ADDED to the population -- the
# pico-routes leg that refutes "neither upstream can be made to publish through
# wz's router-role session", and the new fully-foreign stamp leg that replaces
# it. 198 + 2 = 200. REACHED holds at 34 and AMBIGUOUS at 44: both citations are
# rooted and unambiguous, and no atom left the population.
# R2624 — 200 -> 203, RISING because no atom retired: `time-hlc` stays PARTIAL on
# its last clause (the `drop_future_timestamp: true` arm), so it is still graded
# and the correction's three wz citations join the population -- the two new
# inbound-timestamp legs and the forwarder call site the next round has to
# change. 200 + 3 = 203. REACHED holds at 34 and AMBIGUOUS at 44.
# R2626 — 203 -> 197, FALLING because an atom RETIRED: `time-hlc` re-graded
# PARTIAL -> COMPLETE, so its whole reason leaves the graded population and takes
# its six resolving wz citations with it. Nothing is added back: this round wrote
# no OTHER partial atom's reason, and the citations it added went into the
# retiring atom's own text, which is no longer read here. 203 - 6 = 197.
# R2627 — 197 -> 201, RISING even though an atom RETIRED, because the round also
# rewrote ANOTHER partial atom's reason. Both halves were measured with this
# module's own `citation_audit`, per atom, over origin's store and this one:
# `access-extauth-pubkey` re-graded COMPLETE and took its two resolving wz
# citations with it (-2); `session-extauth` stays PARTIAL and gained a correction
# with six (+6) -- four rooted paths to the store modules, the session identity
# reader and the handshake drive, plus the bare `auth_dispatch.rs` and
# `session_actions.rs` naming what R2411 had claimed. 197 - 2 + 6 = 201.
# AMBIGUOUS holds at 42: neither atom's changed citations were ambiguous.
# R2631 — 201 -> 181, FALLING because an atom retired, and falling by far more than
# any retirement above because `session-extauth` had been re-measured and corrected
# more often than most: its reason took TWENTY-ONE resolving wz citations with it
# (-21). Something was added back, as at R2627, and measured the same way: the
# `access-acl` correction names one rooted path to the ACL crate (+1, 8 -> 9).
# Both halves read with `citation_audit` per atom over origin's store and this
# one. 201 - 21 + 1 = 181. AMBIGUOUS holds at 42.
# R2641 — 181 -> 177, FALLING because `router-hat-router` retired. Its reason
# took FOUR resolving wz citations with it and nothing was added back: the
# round's own CORRECTION cites the interop lane and the mesh lane by rooted
# path, but it rides on the reason that LEFT the population, so it adds
# nothing here. Unlike R2627 and R2631 this retirement is therefore a plain
# subtraction. MEASURED with `citation_audit` over origin's store and this one,
# by re-inserting the atom's old reason into the live population: doing so
# restores 177 -> 181 and 38 -> 42 exactly, so both drops are this atom's and
# no other atom moved. 181 - 4 = 177.
# R2642 — 177 -> 179, RISING, and rising for the ordinary reason a correction
# does: `config-mutate-runtime` stays PARTIAL, so its reason stays in this
# population, and R2642's CORRECTION cites two more tracked wz files by rooted
# path — the config registry it added and the gate that derives it. AMBIGUOUS
# holds at 38 (neither citation is ambiguous) and the unpinned upstream total
# moves 306 -> 307 on the one anchored upstream citation that correction makes.
# MEASURED by substituting origin's copy of that one reason back into the live
# population: doing so restores 179 -> 177 and leaves 38 and the upstream count
# where they were, so both the rise and its size are this atom's alone.
# 177 + 2 = 179.
# R2646 — 179 -> 185, RISING, and for the same ordinary reason R2642's rise had:
# `adminspace-write` stays PARTIAL, so its reason stays in this population, and
# this round's CORRECTION cites six more tracked wz files by rooted path — the
# two forwarder planes whose dispatch was the delete half's real base, the
# decoder and the config seam that carry the intent, the control that pins the
# validator refutation, and the gate whose selftest anchor moved with them.
# AMBIGUOUS holds at 38 (none of the six is ambiguous) and the unpinned upstream
# total moves 307 -> 311 on the four anchored upstream citations the correction
# adds. MEASURED by the re-insertion this file's earlier entries use: putting
# origin's copy of that ONE reason back into the live population restores
# 185 -> 179 and leaves 38 exactly where it was, so both the rise and its size
# are this atom's alone and no surviving atom moved. 179 + 6 = 185.
# R2647 — 185 -> 187, RISING, and for the ordinary reason again:
# `config-mutate-runtime` stays PARTIAL, so its reason stays in this population,
# and this round's CORRECTION cites two more tracked wz files by rooted path —
# `remove_by_key`, which made its deletion residual untrue AS WRITTEN without
# closing it (the delete half is exactly as wide as the write half, two keys),
# and the demo's `--config` expansion, which is why "wz honours a key" and "wz
# applies it" are two statements rather than one. AMBIGUOUS holds at 38 and the
# unpinned upstream total moves 311 -> 312 on the one anchored upstream citation
# that correction adds. MEASURED by the same re-insertion this file's earlier
# entries use: putting origin's copy of that ONE reason back into the live
# population restores 187 -> 185 and leaves 38 exactly where it was, so both the
# rise and its size are this atom's alone. 185 + 2 = 187.
# R2652 — 187 -> 190, RISING, and the same atom a third time:
# `config-mutate-runtime` stays PARTIAL, so its reason stays in this population,
# and this round's CORRECTION closes its seven-key read-axis clause by citing the
# three tracked files that closed it — the retention slice (`config.rs` @
# `acl_inputs`), the compile (`zenoh_config.rs` @ `acl_config_from_inputs`), and
# the demo's own drop list, which is why the five keys are honoured by the READER
# and reach no argv. MEASURED with THIS FILE'S OWN `citation_audit`, driven over
# that one reason in both versions rather than by re-inserting origin's copy into
# the live store: origin's body answers 5 wz / 2 ambiguous / 14 upstream and the
# new one answers 8 / 2 / 14. So the rise is +3, it is this atom's alone, and
# nothing ambiguous or upstream moved with it. 187 + 3 = 190.
# R2654 — 190 -> 192, RISING, and a DIFFERENT atom this time: `adminspace-write`
# stays PARTIAL, so its reason stays in this population, and this round's
# CORRECTION cites the one file that half-paid its residual twice — the
# sink-taking write (`config.rs` @ `set_by_key_with`) and the subtree settle the
# delete half needed (`config.rs` @ `settle_acl_subtree`). MEASURED with THIS
# FILE'S OWN `citation_audit` over that one reason in both versions: origin's
# body answers 10 wz / 0 ambiguous / 6 upstream and the new one answers
# 12 / 0 / 6. So the rise is +2, it is this atom's alone, and nothing ambiguous
# or upstream moved with it. 190 + 2 = 192.
# R2655 — 192 -> 194, the same atom a second round running, and for the same
# shape: `adminspace-write` stays PARTIAL on its one remaining clause, so its
# reason stays in this population, and this round's CORRECTION cites the two
# files that paid the clause beside it — the Del originator
# (`linkstate_forward.rs` @ `publish_delete`) and the wire witness
# (`wz_router_hat_connect_reconcile.rs` @ the link-weight write leg). MEASURED
# with THIS FILE'S OWN `citation_audit` over that one reason in both versions:
# 12 wz / 0 ambiguous / 6 upstream becomes 14 / 0 / 6. So the rise is +2, it is
# this atom's alone, and nothing ambiguous or upstream moved. 192 + 2 = 194.
# R2657 — 194 -> 196, `adminspace-write` a third round running: it stays PARTIAL
# on the clause this round FOUND rather than the one it built, so its reason
# stays in this population and the CORRECTION cites the two files that carry the
# finding — the member route (`config.rs` @ `member_write`) and the decoder whose
# slash test hides a honoured single-segment key (`adminspace.rs`). MEASURED with
# THIS FILE'S OWN `citation_audit` over that one reason in both versions:
# 14 wz / 0 ambiguous / 6 upstream becomes 16 / 0 / 7. The rise is +2 wz, this
# atom's alone; AMBIGUOUS held, and the one UPSTREAM occurrence the correction
# adds rides the unpinned total this gate prints and does not judge. 194 + 2 = 196.
# R2661 — 196 -> 204, `adminspace-write` a FOURTH round running, and the rise is
# larger because this round's CORRECTION covers THREE rounds: R2658 and R2660
# landed without one, which is open debt 756's subject exactly. The atom stays
# PARTIAL, so its reason stays in this population. The files the correction
# cites are the ones that carry the three closures and the one residual: the
# vocabulary join (`lib.rs` @ `admin_write_knows_config_key` and
# @ `mod admin_write_vocabulary_tests`), the space itself (`adminspace.rs`
# @ `pub struct AdminConfigWriteSpace` and @ `pub fn subkey`), the composition
# that keeps it from being inert on a slim profile (`Cargo.toml`
# @ `adminspace-core`, `keyexpr_match.rs` @ `fn chunk_intersects`), and the
# residual that is NOT in this crate (`linkstate_forward.rs`
# @ `fn dispatch_local_subscribers`, `pubsub.rs` @ `fn fire_to_subscribers`,
# with `query.rs` @ `fn matches` as the plane that already migrated).
# MEASURED with THIS FILE'S OWN `citation_audit` over that ONE reason in both
# versions -- origin's body against the new one, never by diffing the totals,
# which cannot say whose the rise is: 16 wz / 0 ambiguous / 7 upstream becomes
# 24 / 0 / 9. The rise is +8 wz, this atom's ALONE; AMBIGUOUS held at 0, and the
# +2 UPSTREAM rides the unpinned total this gate prints and does not judge.
# 196 + 8 = 204, which is the number the gate reported.
# R2663 -- 204 -> 180, and it is the SAME re-grade as PIN_REACHED above.
# `adminspace-write` is COMPLETE, so `partial_atoms()` no longer admits its
# reason and the wz citations it contributed leave this population WITH it.
# That distinction is load-bearing and is the reason this block exists: this is
# a POPULATION change, not a citation removal -- the new body carries MORE
# citations than the old one, not fewer, so a reader who assumed the fall meant
# anchors were deleted would look for a deletion that never happened.
# MEASURED with THIS FILE'S OWN `citation_audit` over that ONE reason in both
# versions -- origin's PARTIAL body against the COMPLETE one -- never by diffing
# the totals, which cannot say whose the fall is: the origin body audits
# 24 wz / 0 ambiguous / 9 upstream, the new one 32 / 0 / 10. 204 - 24 = 180,
# which is the number the gate reported. AMBIGUOUS held at 0 for this atom in
# BOTH versions, which is why PIN_AMBIGUOUS does not move.
# R2664 -- 180 -> 181. `config-mutate-runtime` stays PARTIAL, so its reason stays
# in this population and a rewrite of it reaches this page directly. The round
# re-measured that atom's three residuals before acting on it and TWO came back
# false: deletion exists (`remove_by_key`), and the runtime-mutable surface is
# ten keys across two sinks rather than the one typed slice the clause claims.
# The new wz anchor is the config module the corrections cite by symbol.
# MEASURED with THIS FILE'S OWN `citation_audit` over that ONE reason in both
# versions -- origin's body against the corrected one -- never by diffing the
# totals, which cannot say whose the rise is: 8 wz / 2 ambiguous / 14 upstream
# becomes 9 / 2 / 16. The rise is +1 wz, this atom's ALONE; AMBIGUOUS held at 2,
# which is why PIN_AMBIGUOUS does not move, and the +2 UPSTREAM rides the
# unpinned total this gate prints and does not judge. 180 + 1 = 181.
# R2668 -- 181 -> 172, the same re-grade as PIN_REACHED above.
# `config-mutate-runtime` is COMPLETE, so `partial_atoms()` no longer admits its
# reason and the 9 unique wz citations it contributed leave the population WITH
# it. A POPULATION change, not a citation removal: the reason GREW in this round
# (the correction carries the re-audit), and it still leaves whole.
# MEASURED with THIS FILE'S OWN `citation_audit` over the population with and
# without that one atom -- never by diffing the totals, which cannot say whose
# the fall is: 181 - 9 = 172, and the live gate reported 172.
# R2680 -- 138 -> 137, the same re-grade as PIN_REACHED above.
# `rest-http-bridge` is COMPLETE, so `partial_atoms()` no longer admits its
# reason and the 1 unique wz citation it contributed leaves the population WITH
# it. A POPULATION change, not a citation removal: the reason GREW this round
# (the regrade appends 5249 bytes to a body preserved byte for byte), and it
# still leaves whole. MEASURED with THIS FILE'S OWN `citation_audit` over the
# population with and without that one atom -- never by diffing the totals,
# which cannot say whose the fall is: the atom's pre-regrade reason alone scores
# wz=1 / ambiguous=9 / upstream=4, and 138 - 1 = 137.
# R2686 -- 137 -> 130. The atom is `adminspace-router-linkstate`, graded
# COMPLETE by R2685, and the 7 unique wz citations it contributed leave the
# population WITH it. A POPULATION change, not a citation removal -- and as at
# R2680, the reason GREW while leaving: the regrade appends to a 6965-byte body.
# MEASURED with THIS FILE'S OWN `citation_audit` over the population with and
# without that one atom, never by diffing the totals. The atom's PRE-REGRADE
# reason alone scores wz=7 / ambiguous=0 / upstream=7, and re-inserting it into
# the live 28-atom population reproduces 137 / 22 / 261 exactly -- which is what
# `origin/main` reports, that tree still carrying the pre-regrade reason. The
# live population without it is 130 / 22 / 254. 137 - 7 = 130.
# R2690 -- 130 -> 131. The atom is `adminspace-introspection-handlers`, whose
# reason this round appended a clause to, and the +1 is ONE citation MOVING
# BUCKETS rather than a new one arriving: the clause first named `observer.rs`
# bare, which is a tracked file in TWO crates, so it scored ambiguous and pushed
# AMBIGUOUS to 23 against its pin of 22. Rooting it to
# `crates/wz-session-core/src/observer.rs` -- the fix this census prescribes,
# against raising that pin -- resolves it to one tracked file, so AMBIGUOUS
# falls back to 22 and this count takes the same citation instead. The two
# numbers moved in opposite directions by one, in the same edit, which is what
# says it is a move and not an addition. The R2360 note above records the same
# bucket-shift from the other side -- a requote that LANDED in ambiguous -- and
# was paid by DELETION, correctly: what it reproduced was a STALE citation, so
# the corpus was better without it. This one is the opposite case. The citation
# is live, it is load-bearing for the clause it sits in, and rooting it is what
# the gate asks for; so the resolved count is where it belongs and this pin is
# the one that moves.
#
# R2694 -- 131 -> 125, the SAME atom one round later and by the opposite event.
# `adminspace-introspection-handlers` went COMPLETE, so its reason leaves the
# PARTIAL corpus this census reads and takes its six resolved wz citations with
# it -- including the one R2690 rooted just above. AMBIGUOUS does NOT move, and
# that is a measurement rather than an oversight: R2690's note records that this
# reason's only ambiguous citation was the one it rooted INTO this bucket, so by
# the time the atom retired it held none left to remove. The arithmetic closes
# exactly, which is the property that distinguishes a retirement from a drift.
# R2697 — 125 -> 128. The same arrival as PIN_REACHED above:
# `session-close-ingress` re-enters the PARTIAL population and brings its own
# reason's wz citations with it. THREE, measured by the census rather than
# counted off the reason, which is the rule this file states for itself — a
# ceiling moved on a different measurement than the one checked against it is a
# ceiling nobody can reason about.
# R2701 — 128 -> 132. `access-acl`'s reason gained a correction that WITHDRAWS a
# clause, and a withdrawal costs citations rather than saving them: saying the
# cert-common-name axis is built names the rule field, the matcher, the link
# subject it reads and the end-to-end witness, which is four tracked wz files
# where the stale clause named none. READ off the census's own FAIL line, which
# printed 132; the reason was never counted by hand. REACHED and AMBIGUOUS both
# hold, and that is the expected shape here rather than a lucky one: the atom
# neither entered nor left the PARTIAL population this round, and every added
# citation is rooted at a tracked file, so neither bucket has a reason to move.
# R2702 — 132 -> 119, and the whole drop is one retirement: `access-acl` graded
# COMPLETE and its reason leaves the PARTIAL population carrying every wz
# citation it had accumulated, including the four R2701 added and the several
# this round's correction added. AMBIGUOUS holds at 23, which is the measurement
# that says the departing citations were all ROOTED — an atom leaving with
# ambiguous citations of its own would have moved that pin too, as `time-hlc`
# and `router-hat-router` did above. READ off the census's own FAIL line.
# R2703 — 119 -> 109, and the round's two moves on this pin are recorded as the
# ONE net move they landed as, because they share a commit. First the reason
# gained a correction WITHDRAWING an already-closed residual, which COSTS
# citations rather than saving them (proving the nested-JSON clause was already
# closed means naming the renderer that closes it and the callback whose comment
# states the remaining gap, where the stale clause named neither): 119 -> 121.
# Then the atom RETIRED — the slow-consumer divergence is discharged and it
# grades COMPLETE — so its whole citation set leaves the counted population with
# it: 121 -> 109. That the retirement takes MORE than the correction added is
# the expected shape; this reason is one of the most heavily cited in the store.
# All three pins in this file fall together on that one departure, which is what
# says a departure rather than a citation moving between buckets. READ off the
# census's own FAIL line, not computed from the two deltas above.
# R2704 — 109 -> 112. `transport-link-serial` gains a correction that CLOSES
# three of its four residual clauses and re-scopes the rest, and closing costs
# citations rather than saving them: naming what was built means naming the
# struct that carries the three keys, the function that bounds the handshake
# with `tout`, and the one that answers the interface name -- three tracked wz
# files where the clauses being closed named none. The atom neither enters nor
# leaves the PARTIAL population (two residuals survive, and they turned out to
# be one seam), so REACHED and AMBIGUOUS both hold. READ off the census's own
# FAIL line.
# R2713 — 112 -> 116. `session-close-ingress` gains a correction recording
# residual (a) as BUILT, and building costs citations for the same reason
# closing does: saying what now stands means naming it. The four are the port
# and its consumer (`drive::SessionCloseAuthority`,
# `SessionLifecycleInjector::new`), the row kind that carries a command's key
# (`SwitchboardRowKind::Command` via `EventInjector::inject_command`), and the
# AP enforcement the correction has to name in order to explain why the gate
# could NOT go there (`Session::apply_acl_ingress`, in a crate no MCU profile
# builds). The atom neither enters nor leaves the PARTIAL population —
# residuals (b) and (c) survive — so the other two pins in this file hold, and
# that they held is what says citations moved rather than an atom departing.
# ⚠ ATTRIBUTED, not assumed: the count is 112 at the code commit and 116 at the
# reason commit, measured by checking the store file out at each. The measuring
# change therefore landed one commit before this bump rather than beside it;
# the cause is named here instead, which is what the pin's contract is for.
# READ off the census's own FAIL line.
# R2721 — 116 -> 109. `session-close-ingress` DEPARTS (COMPLETE, residual (c)
# built), and it leaves carrying MORE citations than R2713 added: this round's
# reason append names the four parts the AP binding joins, the binding module
# itself and the lwip drive, each anchored to a tracked wz file. A departure
# takes its reason's WHOLE citation set with it, which is why this drop is not
# the four above run backwards and why the number is read off the census's own
# FAIL line rather than reasoned out from the previous entry's arithmetic.
# R2727 — 109 -> 97. `transport-link-serial` DEPARTS (COMPLETE, `release_on_close`
# built), and it is the heaviest departure this pin has recorded because its
# reason had accreted five rounds of clause-closing prose, each of which had to
# name the tracked wz file it closed against — R2704 alone added three, and this
# round's own append names the retain slot, the writer-task channel, the clear
# helper, the bind site whose verb R2723 changed and the writer handle's abort.
# A departure takes the reason's WHOLE citation set with it, so this is not the
# +3 of R2704 run backwards; the number is READ off the census's own FAIL line,
# `wz citations: 97 against a pin of 109`. AMBIGUOUS holds at 18, which says this
# atom's citations were all rooted rather than spread across buckets.
# R2734 — 97 -> 90, and the same "heaviest departure" reasoning applies again:
# `router-multicast-faces` leaves, and its reason had accreted FOUR rounds of
# clause work (R2732's ACL withdrawal, R2733's behaviour re-statement and its
# same-round resolution, and this round's closing), each naming the tracked wz
# files it closed against. A departure takes the reason's WHOLE citation set
# with it, so this is not any one round's addition run backwards. READ off the
# census's own FAIL line, `wz citations: 90 against a pin of 97`. AMBIGUOUS
# holds at 18, which says this atom's citations were all rooted.
# R2742 — 90 -> 91, ONE citation added by ONE atom's reason and nothing else.
# The atom is `runtime-zero-copy`, whose RX residual this round measured to be
# half false and corrected in place; the correction names the file that made it
# false, `crates/wz-runtime-tokio/src/link_rx_arena.rs`, which resolves to
# exactly one tracked path. PRE-COMPUTED with this module's own
# `citation_audit` over that atom alone, before and after: (wz 1, ambiguous 0,
# upstream 0) became (wz 2, ambiguous 0, upstream 0) — so the whole of this
# move is the one citation, and AMBIGUOUS holding at 18 is that measurement
# agreeing. The correction also names `docs/runtime-crate-tokio.md`, which does
# NOT resolve to a tracked path under this classifier and is why the move is
# one rather than two; that is measured here rather than inferred from a total.
# R2745 — 91 -> 85. Same event as the reached pin above and the same shape as
# R2541's: `adminspace-read` reaching COMPLETE takes its reason's WHOLE citation
# set out of the PARTIAL population, six wz-rooted citations among them. This is
# a DEPARTURE, not any round's additions run backwards — the round's own
# correction added citations to that reason, and they left with it. READ off the
# census's own FAIL line, `wz citations: 85 against a pin of 91`. AMBIGUOUS holds
# at 18, which says this atom's citations were all rooted.
#
# R2746b — 85 -> 86, and this one RISES, which is the ratchet doing what it
# exists for rather than an atom leaving. ONE citation, added by ONE atom's
# reason: `runtime-tokio-uring`'s correction records that wz's io_uring row uses
# fixed buffers where the pinned upstream uses provided buffer groups, and names
# `ARCHITECTURE.md` as the place that DECLARES that divergence — which is what
# turns it from a parity gap a later round would "find" into a design position a
# reader can check. AMBIGUOUS holds at 18, so the new citation is rooted. READ
# off the census's own FAIL line, `wz citations: 86 against a pin of 85`.
#
# R2747 — 86 -> 88, RISING again and by the same atom. `runtime-tokio-uring`'s
# correction records that the first residual's base was a missing STRUCTURE
# rather than a missing wire, and names the two wz files that settle it: the
# new `crates/wz-runtime-tokio/src/link_rx_window.rs` and
# `crates/wz-runtime-tokio/src/uring.rs`, where the framed read now lives.
# PRE-COMPUTED with this module's own `citation_audit` over that atom alone,
# before and after: (wz 2, ambiguous 0, upstream 3) became (wz 4, ambiguous 0,
# upstream 6) — so the whole of this move is those two citations, and the three
# new upstream ones are anchored and land in the unjudged bucket as always.
# AMBIGUOUS holds at 18, which says both new citations are rooted. READ off the
# census's own FAIL line, `wz citations: 88 against a pin of 86`.
#
# R2748 — 88 -> 90, RISING a third time and by the same atom, which is what a
# multi-round build looks like from here. `runtime-tokio-uring`'s correction
# names the two wz files the TASK is built in: the new
# `crates/wz-runtime-tokio/src/uring_reactor.rs`, and
# `crates/wz-runtime-tokio/src/uring.rs` again for the submit/reap split that
# made a reactor expressible. AMBIGUOUS holds at 18, so both are rooted; the
# correction's other new citations are upstream anchors (the manager-scope
# dispatch, the `spawn_blocking` ring worker, and `get_fd` as a required trait
# method) and land in the unjudged bucket as always. READ off the census's own
# FAIL line, `wz citations: 90 against a pin of 88`.
#
# R2750 — 90 -> 91. `runtime-tokio-uring`'s correction names ONE new tracked wz
# file, `crates/wz-runtime-tokio/src/link_ring_fd.rs`, the trait every stream
# read half answers so a link can be selected onto the ring. Its other new
# citations are upstream anchors (the `get_fd` gate, the vsock link's own
# answer, and `Rc<GroupedArenaInner>` for the registered region's lifetime) and
# land in the unjudged bucket as always; `stream_link.rs`, `uring.rs` and
# `uring_reactor.rs` were already cited by this entry, so re-citing them moves
# nothing. AMBIGUOUS holds at 18, so the new one is rooted. READ off the
# census's own FAIL line, `wz citations: 91 against a pin of 90`.
#
# R2752 — 91 -> 84, and DOWNWARD for the same reason `PIN_REACHED` fell: this
# census counts citations in PARTIAL atoms' reasons, and `runtime-tokio-uring`
# retired to COMPLETE, taking its seven tracked wz citations out of the
# population. The pin is bidirectional on purpose — an atom leaving is as much a
# measurement change as one arriving — so this is not a budget being relaxed.
# READ off the census's own FAIL line, `wz citations: 84 against a pin of 91`.
#
# R2762 — 84 -> 96, and the atom is `session-unicast-accept`. Two of the four
# residual clauses R2480 re-declared were measured FALSE at this commit and
# struck by name in that atom's reason: max_sessions, which this session's own
# R2758 had built without recording, and initial_sn, which had been derived
# since 2026-08-15 and was re-asserted twenty-five days later because the
# re-declaration re-measured the UPSTREAM half of the divergence and carried
# the LOCAL half forward. Striking a clause costs citations rather than saving
# them: a struck clause has to SHOW the code that refutes it, where the clause
# it replaces only asserted an absence.
#
# The +12 is accounted for exactly, six per correction, which is the whole
# reason this is a pin move and not a budget being raised: max_sessions cites
# `accept_loop.rs` twice (the live-count comparison and the refusal counter),
# then `config.rs`, `zenoh_config.rs`, `args.rs` and `session_glue.rs`;
# initial_sn cites `initial_sn.rs`, `session_actions.rs` twice (the derivation
# seam and the ring re-seed), then the three holders that FUSE per-handshake
# state into a node-local capability object -- `extauth_usrpwd.rs`,
# `extshm.rs`, `extmultilink.rs` -- which are the three upstream cookie fields
# no carrier here can reach. READ off the census's own FAIL line,
# `wz citations: 96 against a pin of 84`.
#
# R2763 — 96 -> 106, the SAME atom a third time, and the same mechanism: the
# third of R2480's four clauses was measured false and struck, so the reason
# now has to SHOW the code that refutes it. The clause said wz draws its
# cookie nonce once per BUNDLE where upstream draws per HANDSHAKE; it does
# not any more.
#
# The +10 was ATTRIBUTED rather than inferred, because a derived population
# can be pushed over a ratchet by a commit that is itself correct and the
# offending tokens can sit in files that commit never opened (R2757). The
# probe imports this module and runs `citation_audit` over the PARTIAL-atom
# reasons of `origin/main` and of HEAD, per atom: `session-unicast-accept`
# moves 20 -> 30 and NO OTHER ATOM MOVES, which is the whole delta. The
# instrument's own control holds too — the tree that set 96 still reports 96
# through it, which is what says the number is being measured and not
# recomputed by a different rule.
#
# The ten: the struck clause cites `session_actions.rs` four times (the draw
# at the mint, the source slot, the install, and `draw_cookie_nonce` itself),
# `session_glue.rs` and `session_runtime.rs` for the two production seams
# that install it, `extshm.rs` for the boxed-port precedent the slot follows,
# the coop test that pins the fail-closed arm, and `accept_state.rs` twice
# for the per-extension accept-state type this round lands toward the ONE
# clause still standing. READ off the census's own FAIL line,
# `wz citations: 106 against a pin of 96`.
#
# R2774 — 106 -> 108, `session-unicast-accept` a fourth time, and this time
# the clause is NARROWED rather than struck: its CORRECTION says which of the
# stateless clause's states now ride the cookie and are released after
# InitAck, and it shows the two structures that made that expressible --
# `accept_state.rs` @ `pub struct NegotiatedExtensions` and the offer slot in
# `session_actions.rs`. ATTRIBUTED by the same probe as R2763: over
# `origin/main` and over this tree, per atom, `session-unicast-accept` moves
# 30 -> 32 and no other atom moves; the control holds, the pushed tree still
# reports 106. READ off the census's own FAIL line,
# `wz citations: 108 against a pin of 106`.
#
# R2777 — 108 -> 112, `session-unicast-accept` a fifth time. Its CORRECTION
# closes the QoS band (`accept_state.rs` @ `pub enum QosAcceptState {`) and
# then COUNTS what is left against upstream's cookie struct instead of the
# R2774 list, which was short: the peer's region name is admitted at
# `drive.rs` into the `peer_region` slot of `session_actions.rs` and held
# across InitAck, and the head slots are held beside their carried copy
# (`session_actions.rs` @ `carried.peer_zid == peer_zid`). Those are the four.
# ATTRIBUTED by the same probe: over `origin/main` and over this tree, per
# atom, `session-unicast-accept` moves 32 -> 36 and no other atom moves; the
# control holds, the pushed tree still reports 108. READ off the census's own
# FAIL line, `wz citations: 112 against a pin of 108`.
#
# R2779 — 112 -> 115, `session-unicast-accept` a sixth time: its CORRECTION
# closes the auth states and open-debt item 803 together, citing the carried
# state (`accept_state.rs` @ `pub struct AuthAcceptState {`), the per-method
# draw that replaced the fan-out (`auth_dispatch.rs` @ `pub fn
# set_drawn_challenges`) and the InitAck site that feeds it
# (`session_actions.rs` @ `fn draw_auth_challenges`). ATTRIBUTED by the same
# probe: `session-unicast-accept` moves 36 -> 39 and no other atom moves; the
# pushed tree still reports 112. READ off the census's own FAIL line, `wz
# citations: 115 against a pin of 112`.
#
# R2780 — 115 -> 117, `session-unicast-accept` a seventh time: its CORRECTION
# closes the peer's region name, citing the carried state (`accept_state.rs`
# @ `pub struct RegionAcceptState {`) and the group writer's put-back
# (`session_actions.rs` @ `R::with_mutex_mut(&self.peer_region, |s| *s =
# n.region.name());`). ATTRIBUTED by the same probe, the per-atom count over
# the committed store against the working one: `session-unicast-accept` moves
# 39 -> 41 and no other atom moves. READ off the census's own FAIL line, `wz
# citations: 117 against a pin of 115`.
#
# R2782 — 117 -> 119, `session-unicast-accept` an eighth time: its CORRECTION
# closes the cookie's head, citing the one writer of the head slots
# (`session_actions.rs` @ `fn install_accept_head(...)`) and the admitted
# OpenSyn's single entry point (`session_actions.rs` @ `pub(crate) fn
# admit_open_syn(...)`). ATTRIBUTED by the same probe: `session-unicast-accept`
# moves 41 -> 43 and no other atom moves. READ off the census's own FAIL
# line, `wz citations: 119 against a pin of 117`.
#
# R2783 — 119 -> 121, `session-unicast-accept` a ninth time: its CORRECTION
# closes the multilink state, citing the cookie's variable member
# (`accept_cookie.rs` @ `pub struct MultilinkAcceptState(...)`) and the
# InitAck draw that replaced the AP seam's (`session_actions.rs` @ `fn
# draw_multilink_challenge(&self) {`). ATTRIBUTED by the same probe:
# `session-unicast-accept` moves 43 -> 45 and no other atom moves. READ off
# the census's own FAIL line, `wz citations: 121 against a pin of 119`.
#
# R2784 — 121 -> 76, DOWNWARD and by the whole of one atom: `session-unicast-
# accept` is promoted to COMPLETE and leaves the PARTIAL population this
# census reads, taking its 45 resolving citations with it (measured on its HEAD
# reason with `citation_audit`, not subtracted), and the promotion's addendum
# lands in a reason the census no longer reads. No other atom moves. READ off
# the census's own FAIL line, `wz citations: 76 against a pin of 121`.
#
# R2791 — 76 -> 79, RISING: `transport-link-udp` stays PARTIAL and gains three
# wz citations in an appended CORRECTION that re-measures its residuals as one
# base plus two consequences. The three are the reader that withholds the QUIC
# mtu keys from udp (`link_socket.rs` @ `reads_quic_mtu: bool,`), the selection
# point that declares the udp `rel` arm unclaimed
# (`locator.rs` @ `fn reliability_adjusted_proto`), and the verifier that keeps
# chain-to-root
# (`tls_config.rs` @ `impl ServerCertVerifier for AnyServerNameVerifier {`).
# DERIVED with this module's own `citation_audit` over that atom alone, before
# and after: (wz 5, ambiguous 0) -> (wz 8, ambiguous 0). ATTRIBUTED by the
# arithmetic: 76 + 3 = 79, the census's own FAIL line, so no other atom moves
# and AMBIGUOUS correctly holds.
#
# R2798 — 79 -> 83, RISING: `transport-link-udp` stays PARTIAL and gains four
# wz citations in an addendum recording that the base R2796 named is built.
# The four are the wrapped session (`quic_plaintext.rs` @ `struct
# PlainTextSession(Box<dyn crypto::Session>);`), the seam that now takes
# quinn's crypto (`quic_pipeline.rs` @ `pub(crate) fn tls_client_crypto(`),
# the variant's dial (`udp_reliable_pipeline.rs` @ `pub async fn
# dial_udp_reliable(`) and the on-the-wire witness (`udp_reliable_e2e.rs` @
# `async fn reliable_udp_carries_the_stream_bytes_in_the_clear_both_ways()`).
# DERIVED with this module's own `citation_audit` over that atom alone, before
# and after: (wz 8, ambiguous 0) -> (wz 12, ambiguous 0). ATTRIBUTED by the
# arithmetic: 79 + 4 = 83, the census's own FAIL line, so no other atom moves.
#
# R2800 — 83 -> 86, RISING: `storage-backend-filesystem` stays PARTIAL and
# gains three wz citations in an addendum recording that the read seam no
# longer generates its mirror: the seam's owned, fallible read
# (`storage_backend.rs` @ `fn get(&self, key: Option<&str>) ->
# Result<Vec<StoredData>, StorageReadError>;`), the direct exact-key reply
# (`storage_state.rs` @ `fn reply_set(&self, query_keyexpr: &str)`) and the
# external-writer witnesses (`storage_state.rs` @ `mod external_medium {`).
# DERIVED with this module's own `citation_audit` over that atom alone, before
# and after: (wz 5, ambiguous 0) -> (wz 8, ambiguous 0). ATTRIBUTED by the
# arithmetic: 83 + 3 = 86, the census's own FAIL line, so no other atom moves.
#
# R2801 — 86 -> 90, RISING: `storage-backend-filesystem` stays PARTIAL and
# gains four wz citations in the clause recording that the backend IS the
# directory tree now: the key's path (`filesystem_storage.rs` @ `fn
# key_path(&self, key: Option<&str>) -> Option<PathBuf> {`), the listing's
# admission rule (`filesystem_keypath.rs` @ `pub fn is_listable_key(zkey:
# &str) -> bool {`), upstream's row (`filesystem_datainfo.rs` @ `pub fn
# encode(info: &DataInfo) -> Result<Vec<u8>, DataInfoError> {`) and the weak
# hold (`storage_gc_service.rs` @ `let storage = Arc::downgrade(&state);`).
# DERIVED with this module's own `citation_audit` over that atom alone, before
# and after: (wz 8, ambiguous 0) -> (wz 12, ambiguous 0). ATTRIBUTED by the
# arithmetic: 86 + 4 = 90, the census's own FAIL line, so no other atom moves.
# Caught by pre-push gate 2z on the first push of R2801, which landed nothing.
#
# R2804 — 90 -> 78, FALLING, and by the whole of one atom rather than by an
# edit: `storage-backend-filesystem` is COMPLETE, so its reason leaves the
# PARTIAL population this pin counts. Its twelve wz citations go with it --
# the eight it carried through R2801 plus the four this round's own clauses
# add (the typed payload, the property reader, the volume's status body and
# the strict-JSON number emitter). DERIVED with this module's own
# `citation_audit` over that atom alone, which returned (wz 12, ambiguous 0)
# before the grade; ATTRIBUTED by the arithmetic, 90 - 12 = 78, the census's
# own FAIL line, so no other atom moves.
#
# R2810 — 78 -> 66, FALLING by the whole of one atom again: `transport-link-udp`
# is COMPLETE, so its reason leaves the PARTIAL population. DERIVED with
# `citation_audit` over that atom's reason at the commit before the grade,
# which returned (wz 12, ambiguous 0); ATTRIBUTED by the arithmetic, 78 - 12 =
# 66, the census's own FAIL line, so no other atom moves. The grading clause's
# own new wz citations do not count here for the same reason the old ones stop
# counting: the reason is no longer PARTIAL.
#
# R2812 — 66 -> 60, FALLING by the whole of one atom: `query-get` is COMPLETE.
# DERIVED with `citation_audit` over that atom's reason at the commit before
# the grade, which returned (wz 6, ambiguous 5); ATTRIBUTED by the arithmetic,
# 66 - 6 = 60, the census's own FAIL line, so no other atom moves.
#
# R2817 — 60 -> 62, RISING, and it was hosted-red before it was pinned: run
# 35871782802 (fc020c5b, R2814) failed Layer C0 here. R2814 appended a
# CORRECTION to `ext-pubsub-advanced-subscriber`'s reason carrying two anchored
# wz citations -- `advanced_subscriber.rs` @ its `sample_miss_listener` and
# `listeners.rs` @ `pub struct ListenerSet<C> {` -- and did not run this census
# after the store write. DERIVED with `citation_audit` over that atom's reason
# at c7b70d42 and at R2816's tip: (wz 7, ambiguous 0) -> (wz 9, ambiguous 0);
# R2815's and R2816's corrections cite upstream only. ATTRIBUTED by the
# arithmetic, 60 + 2 = 62, the census's own FAIL line, so no other atom moves.
#
# R2819 — 62 -> 53, FALLING by the whole of one atom:
# `ext-pubsub-advanced-subscriber` is COMPLETE. Its reason carried (wz 9,
# ambiguous 0) by the R2817 derivation above, and its R2819 correction was
# appended with the grade, so none of its citations is counted here any more.
# ATTRIBUTED by the arithmetic, 62 - 9 = 53, the census's own FAIL line, and
# PIN_AMBIGUOUS holds at 12, so no other atom moves.
#
# R2820 — 53 -> 44, FALLING by the whole of one atom:
# `adminspace-config-hotreload` is COMPLETE. The census was green at 53 on
# ab9497d1 and this atom's grade is the only one that moved since, so the
# fall is its wz citations and nothing else: 53 - 44 = 9, the census's own
# FAIL line, with PIN_AMBIGUOUS holding at 12 (the atom carried none).
#
# R2845 — 44 -> 46, RISING by the whole of one atom: `transport-stats`
# re-enters as PARTIAL (a multicast transport counts nothing). The census was
# green at 44 on this round's parent and the grade is the only store change
# since, so the rise is that atom's wz citations: 46 - 44 = 2, the census's own
# FAIL line, with PIN_AMBIGUOUS holding at 12.
#
# R2852 — 46 -> 44, FALLING by the whole of the same atom: `transport-stats` is
# COMPLETE again, so the two wz citations R2845 brought in leave with it:
# 46 - 44 = 2, the census's own FAIL line, with PIN_AMBIGUOUS holding at 12.
#
# R2854 — 44 -> 43, FALLING by the whole of one atom: `adminspace-metrics` is
# COMPLETE, and its reason carried one wz citation: 44 - 43 = 1, the census's
# own FAIL line, with PIN_AMBIGUOUS holding at 12.
#
# R2857 — 43 -> 44, RISING by one citation in one atom: `adminspace-core`
# stays PARTIAL, and its R2857 correction refutes the "pure-Session host does
# not enumerate declarations" clause by citing the line that does it,
# `crates/wz-runtime-tokio/src/session/mod.rs`. 44 - 43 = 1, the census's own
# FAIL line (`wz citations: 44 against a pin of 43`), with PIN_AMBIGUOUS holding.
#
# R2858 — 44 -> 47, RISING by three citations in the same atom: its region
# correction cites where the computation lives (`extbound.rs`), the one method
# every host reads it through (`session_actions.rs`), and the wire test that
# witnesses it. 47 - 44 = 3, the census's own FAIL line.
#
# R2860 — 47 -> 43, FALLING by the whole of that atom: `adminspace-core` is
# COMPLETE, so the wz citations its PARTIAL reason carried leave the census
# with it. 47 - 43 = 4, the census's own FAIL line (`wz citations: 43 against
# a pin of 47`), with PIN_AMBIGUOUS holding at 12.
#
# R2862 — 43 -> 46, RISING by three citations in one atom: `transport-shm`
# stays PARTIAL, and its correction cites three wz files: the session-core
# descriptor, the runtime provider's layout pin and the shared POSIX segment
# module. 46 - 43 = 3, the census's own FAIL line.
#
# R2891 — 46 -> 49, RISING by three citations in one atom, and repaid a round
# late: `routing-router` stays PARTIAL, and its R2886 re-grade cites where
# `--router` is canonicalised (`crates/wz-ap-demo/src/args.rs`) and the hat that
# now runs it (`crates/wz-runtime-tokio/src/router_forward.rs`), +2; the R2887
# correction cites `router_forward.rs` once more, +1. ATTRIBUTED by the
# per-atom `citation_audit` over the store at 88960d52, d2282a5b and HEAD
# (5 -> 7 -> 8) with no other atom moving. Hosted Layer C0 read 48 on d2282a5b.
#
# R2898 — 49 -> 41, FALLING by the whole of that atom: `routing-router` is
# COMPLETE, so the eight wz citations its PARTIAL reason carried leave the
# census with it. 49 - 41 = 8, the census's own FAIL line (`wz citations: 41
# against a pin of 49`), with PIN_AMBIGUOUS holding at 12.
#
# R2899 — 41 -> 60, two atoms. `routing-router` RETURNS to PARTIAL and brings
# its reason's fifteen wz citations back (R2898's COMPLETE head cited three,
# the CORRECTION two more); `routing-peer`'s CORRECTION cites four wz files for
# the clauses it closes and narrows, 9 -> 13. ATTRIBUTED by the per-atom
# `citation_audit` over the store at HEAD against the working one, no other
# atom moving. READ off the census's own FAIL line, `wz citations: 60 against
# a pin of 41`, with PIN_AMBIGUOUS holding at 12.
#
# R2900 — 60 -> 47, two atoms. `routing-router` is COMPLETE and its reason's
# fifteen wz citations leave the census with it; `routing-peer`'s CORRECTION
# cites two wz files for the dial clause it closes, 13 -> 15. 60 - 15 + 2 = 47,
# ATTRIBUTED by the per-atom `citation_audit` and READ off the census's own
# FAIL line, `wz citations: 47 against a pin of 60`, PIN_AMBIGUOUS at 12.
#
# R2904 — 47 -> 32, and the 47 was already stale by five. R2901, R2902 and R2903
# each prepended a CORRECTION to `routing-peer`'s PARTIAL reason citing wz files,
# 15 -> 20, and none moved this pin: the census is not a pre-push gate, so the
# three pushes went out green and the hosted runs carried the red, `wz
# citations: 52 against a pin of 47`. `routing-peer` is now COMPLETE and all 20
# of its citations leave the census with it: 52 - 20 = 32, ATTRIBUTED by the
# per-atom `citation_audit` and READ off the census's own FAIL line, `wz
# citations: 32 against a pin of 47`, PIN_AMBIGUOUS holding.
#
# R2906 — 32 -> 35, one atom. `routing-routes`' CORRECTION cites the three wz
# anchors of the relay-QoS build (`QueryReturn`, `relay_response`,
# `set_response_qos`), and it is still PARTIAL, so they enter the census. READ
# off the census's own FAIL line, `wz citations: 35 against a pin of 32`.
#
# R2912 — 35 -> 23, one atom. `routing-routes` left PARTIAL (FOUNDATIONAL:
# its residual built R2908-R2911, its engine retired R2912), and its twelve wz
# citations leave the census with it. READ off the census's own FAIL line, `wz
# citations: 23 against a pin of 35`.
#
# R2914 — 23 -> 21, one atom. `platform-freertos` left PARTIAL (COMPLETE: its
# epoch residual built R2914), and its wz citations leave the census with it.
# READ off the census's own FAIL line, `wz citations: 21 against a pin of 23`.
#
# R2918 — 21 -> 19, one atom. `platform-zephyr` left PARTIAL (COMPLETE), and
# its wz citations leave the census with it. READ off the census's own FAIL
# line, `wz citations: 19 against a pin of 21`.
#
# R2970 — 19 -> 22, one atom. `api-compat-c`'s reason gains the paragraph on
# the session's offer, which cites three wz files (the differential, the offer
# in `wz-capi-c`'s session, the offering accept loop), and the atom is still
# PARTIAL. READ off the census's own FAIL line, `wz citations: 22 against a pin
# of 19`. The same run's `reached: 4 against a pin of 6` and `ambiguous
# citations: 8 against a pin of 9` were already there before this round's
# edit and are not moved here: this round did not make them and has not
# attributed them.
#
# R2971 — 22 -> 25, one atom. `runtime-zero-copy`'s reason gains the paragraph
# on the lent receive frame, which cites three wz files (the owned sample
# payload, `RxBytes`, and the pooled frame's witness), and the atom is still
# PARTIAL. READ off the census's own FAIL line, `wz citations: 25 against a pin
# of 22`; `reached` and `ambiguous` still read 4 and 8 as they did before this
# round, and are still not attributed here.
#
# R2980 — 25 -> 28, one atom. `api-compat-pico`'s reason gains the CORRECTION
# for the advanced publisher, which cites three wz files (the runtime's
# advanced publisher, the pico plane that builds it, and the differential that
# measures it), and the atom is still PARTIAL. READ off the census's own FAIL
# line, `wz citations: 28 against a pin of 25`; `reached` and `ambiguous` hold
# at 4 and 8.
#
# R2983 — 28 -> 31, one atom. `api-compat-pico`'s reason gains the CORRECTION
# for the advanced subscriber, which cites three wz files (the runtime's
# declaration-forms trait, the pico forms that answer it, and the differential
# that measures the result), and the atom is still PARTIAL. READ off the
# census's own FAIL line, `wz citations: 31 against a pin of 28`; `reached` and
# `ambiguous` hold at 4 and 8.
#
# R2986 — 31 -> 40, one atom. `api-compat-pico`'s reason gains the CORRECTION
# for the connectivity plane, which cites nine wz files' anchors (the info
# entry point, the hub, the per-listener delivery, the per-kind link
# properties, the session extras, the differential, the two z_info legs and the
# publisher declaration whose ignored options it names), and the atom is still
# PARTIAL. READ off the census's own FAIL line, `wz citations: 40 against a pin
# of 31`; `reached` and `ambiguous` hold at 4 and 8.
#
# R2991 — 40 -> 51, one atom. `api-compat-pico`'s reason gains the CORRECTION
# for the declared options, which cites eleven wz anchors (the publisher's
# declared QoS, the advanced plane's two declarations, the querier's encoding,
# the detection metadata, the reply express test, the open default, the error
# reply's two ends, the defaults differential and the publisher wire leg), and
# the atom is still PARTIAL. READ off the census's own FAIL line, `wz citations:
# 51 against a pin of 40`; `reached` and `ambiguous` hold at 4 and 8.
#
# R2992 -- 51 -> 15, one atom, and the count FELL. `api-compat-pico` leaves
# PARTIAL for COMPLETE, so the 36 wz anchors its reason carried (51 less the 15
# below; the eight that R2992's own CORRECTION adds never enter) are no longer
# read by this census, which counts PARTIAL atoms only; the 15 that remain belong
# to the five atoms still PARTIAL. READ off the census's own FAIL line, `wz
# citations: 15 against a pin of 51`; `reached` moves 4 -> 3 and `ambiguous`
# 8 -> 2.
#
# R2993 -- 15 -> 16, one atom. `transport-shm`'s reason gains the CORRECTION for
# the payload interop measured against upstream's SHM examples, which cites one
# wz anchor (the Put builder that writes the descriptor as a plain length and
# four varints where zenoh lays it out sliced), and the atom is still PARTIAL.
# READ off the census's own FAIL line, `wz citations: 16 against a pin of 15`;
# `reached` and `ambiguous` hold at 3 and 2.
#
# R2994 -- 16 -> 20, one atom. `platform-macos`'s reason gains the CORRECTION
# that item 851 (unixpipe on macOS) is built, which cites wz anchors in the
# unixpipe module (the std open, the read end, the lock), the runtime's module
# gate and the matrix gate's now-empty gap table, and the atom is still PARTIAL.
# READ off the census's own FAIL line, `wz citations: 20 against a pin of 16`;
# `reached` and `ambiguous` hold at 3 and 2.
#
# R3007 -- 20 -> 22, one atom. `platform-macos`'s reason gains the CORRECTION
# that the serial witnesses opening a pty by device path do not run on macOS,
# which cites two wz anchors (the tokio-serial open in the serial pipeline and
# the cfg that gates those tests off macOS), and the atom is still PARTIAL.
# `platform-windows` gains a CORRECTION that cites none. READ off the census's
# own FAIL line, `wz citations: 22 against a pin of 20`; `reached` and
# `ambiguous` hold at 3 and 2.
#
# R3023 -- 22 -> 16, two atoms. `platform-macos` and `platform-windows` leave PARTIAL
# for FOUNDATIONAL, so their reasons leave this population and take their citations
# with them: the 6 the census had counted across the two, of which the one macOS
# correction above holds two anchors. The new reasons lead with a verdict that cites
# no tracked wz file, and the old text below it no longer counts, because the census
# grades PARTIAL atoms and neither is one. READ off the census's own FAIL line,
# `wz citations: 16 against a pin of 22`; `reached` and `ambiguous` hold at 3 and 2.
#
# R3034 -- 16 -> 20, one atom. `runtime-zero-copy`'s reason gains the UPDATE that the
# batch parse and the sample are no longer copies on the unicast receive path, which
# cites four wz anchors (the decode over a shareable unit, the sample's payload type,
# and the two witnesses that read the kept sample against the pool and against the
# count of holders of a lent storage), and the atom is still PARTIAL on the multicast
# receive path. READ off the census's own FAIL line, `wz citations: 20 against a pin
# of 16`; `reached` and `ambiguous` hold at 3 and 2.
#
# R3035 -- 20 -> 23, one atom. `runtime-zero-copy`'s reason gains the UPDATE that the
# multicast receive path and the reply plane are no longer copies, which cites three wz
# anchors (the multicast entry point that takes the shareable datagram, and the two
# witnesses that read the multicast payload's address and the kept reply's holders), and
# the atom is still PARTIAL on four pieces the update names by whose each is. READ off
# the census's own FAIL line, `wz citations: 23 against a pin of 20`; `reached` and
# `ambiguous` hold at 3 and 2.
#
# R3036 -- 23 -> 27, one atom. `runtime-zero-copy`'s reason gains the UPDATE that decides
# the grade, which cites four wz anchors (the descriptor-ring adapter that constructs the
# DMA arms, the lwIP copy that fills the MCU slot, the arena's writable-state hold of a
# frame samples share, and the completion edge that is the only way into the shared-read
# state), and the atom is still PARTIAL. READ off the census's own FAIL line,
# `wz citations: 27 against a pin of 23`; `reached` and `ambiguous` hold at 3 and 2.
#
# R3037 -- 27 -> 31, one atom. `runtime-zero-copy`'s reason gains the UPDATE that the AP
# host walks the pool's receive lifecycle, which cites four wz anchors (the framing
# loop's completion edge, the arena's completion method, the abandoned-frame witness and
# the uring delivery witness), and the atom is still PARTIAL. READ off the census's own
# FAIL line, `wz citations: 31 against a pin of 27`; `reached` and `ambiguous` hold at 3
# and 2. The census also read one more token as an upstream file, because the anchor
# text `arena.complete(frame)` contains `arena.c`; that bucket is counted and not pinned.
#
# R3038 -- 31 -> 36, one atom. `transport-shm`'s reason gains the UPDATE that the
# provider's lifecycle arm is built, which cites five wz anchors (the guarded
# serialization step, the busy-list collection, the arm that leaves a chunk
# standing for a receiver, the positive twin of the held leg, and the slice walk's
# witness), and the atom is still PARTIAL. READ off the census's own FAIL line,
# `wz citations: 36 against a pin of 31`; `reached` and `ambiguous` hold at 3 and 2.
#
# R3040 -- 36 -> 45, one atom. `transport-shm`'s reason gains the UPDATE that the
# watchdog, the receiver's hold and the handoff acknowledgement are built, which cites
# nine wz anchors (the confirmator, the validation pass, the receiver's hold, the
# mapping-identity check, the AP handoff, the handoff trait, the registry's
# acknowledgement witness, the session-level witness through a real Open exchange, and
# the watchdog leg against upstream's validator), and the atom is still PARTIAL. READ
# off the census's own FAIL line, `wz citations: 45 against a pin of 36`; `reached` and
# `ambiguous` hold at 3 and 2.
#
# R3041 -- 45 -> 47, one atom. `transport-shm`'s reason gains the UPDATE that a Put
# routing refuses still releases and acknowledges its slices, which cites two wz
# anchors (the one un-swap method both paths call, and the witness that sends a Put to
# an id the peer never declared), and the atom is still PARTIAL. READ off the census's
# own FAIL line, `wz citations: 47 against a pin of 45`; `reached` and `ambiguous` hold
# at 3 and 2.
#
# R3042 -- 47 -> 51, one atom. `transport-shm`'s reason gains the UPDATE that the query
# plane is measured against upstream's own programs, which cites four wz anchors (the
# receive-side type that a push registry and a reply registry each hold, the reply
# witness that routing refuses, the upstream leg that asks past the pool, and the pin of
# the query value that ends the session), and the atom is still PARTIAL. READ off the
# census's own FAIL line, `wz citations: 51 against a pin of 47`; `reached` and
# `ambiguous` hold at 3 and 2.
#
# R3052 -- 51 -> 55, two atoms. `api-compat-c`'s reason gains the CORRECTION that the
# receiving half of the C ABI's shared-memory session is built, which cites three wz
# anchors (the session's offer, the accessor that lends a received chunk, and the lane
# the handshake messages ride), and `transport-shm`'s reason gains the UPDATE that the
# runtime has the view the C ABI host reads, which cites one (the view's trait). Both
# atoms are still PARTIAL. READ off the census's own FAIL line, `wz citations: 55
# against a pin of 51`; `reached` and `ambiguous` hold at 3 and 2.
#
# R3056 -- 55 -> 59, one atom. `transport-shm`'s reason gains the UPDATE that the pool is
# built, which cites four wz anchors (the backend trait, the pool backend, the provider
# and the allocation policy enum). The atom is still PARTIAL. READ off the census's own
# FAIL line, `wz citations: 59 against a pin of 55`; `reached` and `ambiguous` hold at 3
# and 2.
#
# R3057 -- 59 -> 61, one atom. `transport-shm`'s reason gains the UPDATE that the pool is
# carved by upstream's own allocator, which cites two wz anchors (the line that builds the
# allocator and the provider's layout reporting). The atom is still PARTIAL. READ off the
# census's own FAIL line, `wz citations: 61 against a pin of 59`; `reached` and `ambiguous`
# hold at 3 and 2.
#
# R3058 -- 61 -> 64, two atoms. `api-compat-c`'s reason gains the UPDATE that the C ABI's
# provider is the runtime's, which cites two wz anchors (the callback adapter and the
# allocation differential), and `transport-shm`'s gains the UPDATE that pins three of the
# provider's behaviours, which cites one (the blocking policy's test). Both atoms are still
# PARTIAL. READ off the census's own FAIL line, `wz citations: 64 against a pin of 61`;
# `reached` and `ambiguous` hold at 3 and 2.
#
# R3059 -- 64 -> 70, two atoms. `api-compat-c`'s reason gains the UPDATE that the sending half
# of the two puts is built, which cites four wz anchors (the outbound payload taker, the
# model's SHM publish, and the two legs that witness it against upstream's own subscriber
# and against the real library's local delivery), and `transport-shm`'s gains the UPDATE
# for the declared-key publish and the local leg, which cites two (the aliased publish and
# the receiver's view). Both atoms are still PARTIAL. READ off the census's own FAIL line,
# `wz citations: 70 against a pin of 64`; `reached` and `ambiguous` hold at 3 and 2.
#
# R3060 -- 70 -> 73, one atom. `api-compat-c`'s reason gains the UPDATE that the value of a
# get and of a querier is sent as its chunk, which names three wz paths (the value taker,
# the leg helper and the file of the two legs that witness it against upstream's own
# queryable; the second leg is named as the same file's and costs no path of its own). The
# census counts a PATH it can resolve, not an anchor, which is why four anchors are three.
# The atom is still PARTIAL. READ off the census's own FAIL line, `wz citations: 73 against
# a pin of 70`; `reached` and `ambiguous` hold at 3 and 2.
#
# R3061 -- 73 -> 84, two atoms. `api-compat-c`'s reason gains the UPDATE that a C queryable
# is handed the value of a query as the chunk, which names eight wz paths (the shareable
# query view, the slice collector, the session core's loopback entry point, the C marshal,
# the UTF-8 check in the byte conversion, and the three files of the witnesses: the
# same-session differential, the file of the shared-memory legs, and the conversion
# differential), and `transport-shm`'s gains the UPDATE for the shareable unswap of a query
# value, which names three (the unswap, the view accessor and the runtime's local leg).
# Both atoms are still PARTIAL. READ off the census's own FAIL line, `wz citations: 84
# against a pin of 73`; `reached` and `ambiguous` hold at 3 and 2.
#
# R3062 -- 84 -> 99, two atoms. `api-compat-c`'s reason gains the UPDATE that a C queryable's
# reply that is a chunk is sent as shared memory and a C getter is handed one as the buffer,
# which names the seam's carrier, the sending trait and its runtime implementation, the
# offer-aware conversion, the Response builder's descriptor setter, the send that reports,
# the runtime's one drain function, the C ABI's outbound reply and its reply marshal, and the
# files of the witnesses; and `transport-shm`'s gains the UPDATE for the reply half, which
# names the handle, the builder and the owning reservation. Both atoms are still PARTIAL. READ
# off the census's own FAIL line, `wz citations: 99 against a pin of 84`, rather than summed
# from the prose, because the count is of resolved paths per reason and the same file named
# in two reasons is counted in each; `reached` and `ambiguous` hold at 3 and 2.
#
# R3063 -- 99 -> 108, two atoms. `api-compat-c`'s reason gains the UPDATE that a chunk put through
# an advanced publisher is sent, cached and replayed as the chunk, and that a cache-only advanced
# publisher is dead on wz, which names the C ABI's put, the faces' fan-out, the publisher's put
# body and its plane's shared-memory send, the cache's shared handle, and the two places the
# dead declaration comes from; and `transport-shm`'s gains the UPDATE for the cached sample,
# which names the cache's handle. Both atoms are still PARTIAL. READ off the census's own FAIL
# line, `wz citations: 108 against a pin of 99`, for the reason the R3062 note gives.
#
# R3064 -- 108 -> 120, one atom. `api-compat-c`'s reason gains the UPDATE that a cache-only
# advanced publisher works, that a declaration the session refuses is refused, and that the
# in-process plane holds every shape of advanced subscriber; it names the node clock's
# construction and its installation on the plane and the faces, the config reader's clock map,
# the two removed off-runtime preconditions, the registry's declaration result and the C ABI's
# error code, the plane's session-local queries, and the three witnesses. `transport-shm` is not
# touched and is still PARTIAL beside it. READ off the census's own FAIL line, `wz citations: 120
# against a pin of 108`, for the reason the R3062 note gives.
#
# R3065 -- 120 -> 130, one atom. `api-compat-c`'s reason gains the UPDATE that a sender sends a
# buffer's descriptor only to a peer whose reader can resolve its protocol: it names the
# establishment's recording of the peer's list, the authenticator's read of it, the buffer's
# protocol, the actions' one admit question and the put site that asks it, the differential that
# judges it, and the three places of the receiving half it measured and did not build (the
# reader's POSIX-only refusal, the advertised list, the C storage's only reader). `transport-shm`
# is not touched and is still PARTIAL beside it. READ off the census's own FAIL line, `wz
# citations: 130 against a pin of 120`, for the reason the R3062 note gives.
#
# R3066 -- 130 -> 141, one atom. `api-compat-c`'s reason gains the UPDATE that a session can be
# opened over a client storage: it names the runtime's reader of clients and the one place a
# chunk of another protocol is mapped through a client, the list type the offer carries and the
# authenticator built from it, the registry's installation of the reader on the plane and every
# face, the stance that takes reader and list from one set, the two exported symbols, the
# witness and the census row that fell to zero. `transport-shm` is not touched and is still
# PARTIAL beside it. READ off the census's own FAIL line, `wz citations: 141 against a pin of
# 130`, for the reason the R3062 note gives.
#
# R3067 -- 141 -> 156, one atom. `api-compat-c`'s reason gains the UPDATE that a session's roles
# are a set: it names the listener's bind and the local task its accept loop runs as, the
# client's held and unserved listener, the drive of a session with no endpoint, the dial role's
# own face-id space, the registry's one-face-per-node rule and the loop's question that asks it,
# the C ABI's answer by role, the three differentials, the oracle-free witness and the pico
# refusal it leaves in place. `transport-shm` is not touched and is still PARTIAL beside it.
# READ off the census's own FAIL line, `wz citations: 156 against a pin of 141`, for the reason
# the R3062 note gives.
#
# R3069 -- 156 -> 168, one atom. `api-compat-c`'s reason gains the UPDATE that a delivery a session
# makes to itself runs inside the call that causes it: it names the field the calling ABI chooses
# the plane's drain by and the two ABIs' answers, the session's owned local leg and the fan-out
# whose last leg consumes, the differential, the oracle-free tests with their control, and the
# runtime test of the hand-over's three answers. `transport-shm` is not touched and is still
# PARTIAL beside it. READ off the census's own FAIL line, `wz citations: 168 against a pin of
# 156`, for the reason the R3062 note gives. A first draft named four modules by bare file name
# and the census counted two of them AMBIGUOUS (ambiguous 4 against a pin of 2): a file name that
# several tracked files share is not a citation, so the sentence was rewritten and the pin holds.
#
# R3070 -- 168 -> 188, one atom. `api-compat-c`'s reason gains the UPDATE that a session told
# nothing scouts for the nodes to join: it names the plan and its resolution, the C ABI's call to
# it and pico's absence of one, the loop that acts on each answer as it arrives, the peer's
# connector and the client's search, the zid check on a scouted link, the rule that the open's
# window belongs to a session's own endpoints, the runtime gate it needed, the chunk-hand type the
# push before it had to repair, and the four differentials and three oracle-free tests.
# `transport-shm` is not touched and is still PARTIAL beside it. READ off the census's own FAIL
# line, `wz citations: 188 against a pin of 168`, for the reason the R3062 note gives.
#
# R3071 -- 188 -> 202, one atom. `api-compat-c`'s reason gains the UPDATE that a session that
# listens answers a Scout and is found: it names the pure decision that picks the locator list by
# the asker's address, the expansion of an unspecified bind, the responder's join on every
# interface, the advertised locators and the responder's bind and start (and where a searching
# client starts it), the differentials and the oracle-free rows, and the const that states the
# listening drop-ins do not scout. `transport-shm` is not touched and is still PARTIAL beside it.
# READ off the census's own FAIL line, `wz citations: 202 against a pin of 188`, for the reason
# the R3062 note gives.
#
# R3072 -- 202 -> 210, one atom. `api-compat-c`'s reason gains the UPDATE that a session that
# states no listener binds the one its role binds by default: it names the config's own default
# table, the function that reads the endpoint a session listens on, the stated-empty shape of the
# Hello differential, the two Layer M rows, and the group the roles file gave each test.
# `transport-shm` is not touched and is still PARTIAL beside it. READ off the census's own FAIL
# line, `wz citations: 210 against a pin of 202`, for the reason the R3062 note gives.
#
# R3073 -- 210 -> 217, one atom. `api-compat-c`'s reason gains the UPDATE that a peer ends what it
# replays to a new peer with the initial interest's Final: it names the pure rule and its id, the
# runtime session's sender, the resource flag the two ABIs set differently, the scouting filter
# against the configured endpoints, and the dial row that isolates the Final. `transport-shm` is
# not touched and is still PARTIAL beside it. READ off the census's own FAIL line,
# `wz citations: 217 against a pin of 210`, for the reason the R3062 note gives.
#
# R3074 -- 217 -> 224, one atom. `api-compat-c`'s reason gains the UPDATE that a session gossips:
# it names the pure rules and the lock around them, the registry's field that holds the plane, the
# drive thread's stack, and the three rows that witness it (the differential row, its control, and
# the one that reads wz alone). `transport-shm` is not touched and is still PARTIAL beside it.
# READ off the census's own FAIL line, `wz citations: 224 against a pin of 217`, for the reason
# the R3062 note gives; it read 221 while the two new files were not yet tracked, because a
# citation counts only when it resolves to a TRACKED wz file, and 224 once they were.
#
# R3075 -- 224 -> 233, one atom. `api-compat-c`'s reason gains the UPDATE that a C session reads
# the four gossip keys it acts on: it names the config reader's list of keys a C session acts on,
# the policy type and the stance field that carries it, and the four differential rows that
# witness the keys. `transport-shm` is not touched and is still PARTIAL beside it. READ off the
# census's own FAIL line, `wz citations: 233 against a pin of 224`, for the reason the R3062 note
# gives.
#
# R3076 -- 233 -> 241, one atom. `api-compat-c`'s reason gains the UPDATE that a C session binds
# every endpoint its `listen` states: it names the function that reads the endpoints, the bind step
# and the per-listener range of face ids, the locator list a Hello and a gossip entry carry, and the
# four rows that witness it (the three differential rows and the one that reads wz alone).
# `transport-shm` is not touched and is still PARTIAL beside it. READ off the census's own FAIL
# line, `wz citations: 241 against a pin of 233`, for the reason the R3062 note gives.
#
# R3077 -- 241 -> 242, one atom. `api-compat-c`'s reason gains the CORRECTION that a Hello's locators
# are not in the config's order: it names the differential test's reader of Hello lines, which now
# sorts the locators of a node with several listeners. `transport-shm` is not touched and is still
# PARTIAL beside it. READ off the census's own FAIL line, `wz citations: 242 against a pin of 241`,
# for the reason the R3062 note gives.
#
# R3089 -- 242 -> 251, one atom. `api-compat-c`'s reason gains the UPDATE that a C session retries a
# bind inside its listen budget and names a listener that bound late in its Hello: it names the
# runtime's bind-phase driver and its background loop, the C ABI's phase type and its reader, the
# holder of the endpoints left to the background, the responder's shared handle and the identity's
# extension, and the two rows that witness it (the differential row and the one that reads wz
# alone). `transport-shm` is not touched and is still PARTIAL beside it. READ off the census's own
# FAIL line, `wz citations: 251 against a pin of 242`, for the reason the R3062 note gives.
#
# R3090 -- 251 -> 255, one atom. `api-compat-c`'s reason gains the UPDATE that the pico ABI opens a
# config which states `listen` and `connect` together, and that a timing flake of the C ABI's clock
# test is repaid: it names the pico ABI's open, the differential row and the test on wz alone that
# witness the first, and the clock test the second. `transport-shm` is not touched and is still
# PARTIAL beside it. READ off the census's own FAIL line, `wz citations: 255 against a pin of 251`,
# for the reason the R3062 note gives.
#
# R3093 -- 255 -> 257, one atom. `api-compat-c`'s reason gains the UPDATE that a pico listener ends
# what it replays with the Final of the initial interest, so a zenoh peer that dials it is not left
# to wait out `scouting/delay`: it names the pico ABI's stance flag and the one differential row that
# witnesses it. `transport-shm` is not touched and is still PARTIAL beside it. READ off the census's
# own FAIL line, `wz citations: 257 against a pin of 255`, for the reason the R3062 note gives.
#
# R3096 -- 257 -> 259, one atom. `api-compat-c`'s reason gains the UPDATE that the gossip half of a
# listener bound late is witnessed: it names the differential row that witnesses it and the function
# whose mutation turns the row red. `transport-shm` is not touched and is still PARTIAL beside it.
# READ off the census's own FAIL line, `wz citations: 259 against a pin of 257`, for the reason the
# R3062 note gives.
#
# R3099 -- 259 -> 264, one atom. `transport-shm`'s reason gains the UPDATE that a router holds the
# chunk of a Put it routes and sends each link what its peer can read: it names the relay, the
# resolver's hold, the face's relayed send, the rewrite of the Put's slices and the leg that
# witnesses the two readers. `api-compat-c` is not touched and is still PARTIAL beside it. READ off
# the census's own FAIL line, `wz citations: 264 against a pin of 259`, for the reason the R3062
# note gives.
#
# R3103 -- 264 -> 270, one atom. `transport-shm`'s reason gains the UPDATE that a router holds the
# chunk of the value of a query and of a reply it routes and sends each link what its peer can
# read: it names the relay's message type, the session core's one decision per slice, the two
# rewrites and the codec's error reply that has no sliced layout. `api-compat-c` is not touched and
# is still PARTIAL beside it. READ off the census's own FAIL line, `wz citations: 270 against a pin
# of 264`, for the reason the R3062 note gives.
#
# R3104 -- 270 -> 271, one atom. `transport-shm`'s reason gains a CORRECTION that takes the error
# reply out of its open clauses, and it names the error reply's codec once more, which is the one
# citation the census counts. `api-compat-c` is not touched and is still PARTIAL beside it. READ
# off the census's own FAIL line, `wz citations: 271 against a pin of 270`.
#
# R3106 -- 271 -> 275, one atom. `transport-shm`'s reason gains the UPDATE that a receiver maps a
# pool's data segment once: it names the reader's cache of data segments, the rule that a mapping
# is trusted only while its name names its object, the sweep that lets go of a segment that is
# gone, and the interop leg that counts the mappings against zenoh's own headers. `api-compat-c`
# is not touched and is still PARTIAL beside it. READ off the census's own FAIL line, `wz
# citations: 275 against a pin of 271`.
#
# R3110 -- 275 -> 280, one atom. `transport-shm`'s reason gains the UPDATE that wz as a sender
# declares counters and keeps every chunk it sends confirmed until the peer acknowledges it: it
# names the sender's handoff trait, the session core's transaction around a message that carries a
# buffer, the runtime's confirmation of a sent chunk, the watchdog tick's poll of the counters, and
# the interop leg that reads the late reader's delivery and the release against zenoh's own
# subscriber. `api-compat-c` is not touched and is still PARTIAL beside it. READ off the census's
# own FAIL line, `wz citations: 280 against a pin of 275`.
#
# R3111 -- 280 -> 284, one atom. `transport-shm`'s reason gains the UPDATE that a link that is not
# reliable is declared no counters: it names the core's declaration of the counter block, the
# session's reading of the link's reliability off its driver, the auth segment's test that one
# session declares counters over a stream link and none over a datagram link, and the runtime's
# own auth segment per session. `api-compat-c` is not touched and is still PARTIAL beside it. READ
# off the census's own FAIL line, `wz citations: 284 against a pin of 280`.
#
# R3122 -- 284 -> 289, one atom. `transport-shm`'s reason gains the UPDATE that the sender's handoff
# belongs to a link and a message is counted on the link it leaves on: it names the link's field
# that keeps the handoff, the declaration an Open message hands back with its extension, the
# authenticator's lease of a handoff, the session's one definition of the priority a message is
# routed on, and the runtime test that a publish through the real entry is counted on the link it
# leaves on. `api-compat-c` is not touched and is still PARTIAL beside it. READ off the census's
# own FAIL line, `wz citations: 289 against a pin of 284`.
#
# R3123 -- 289 -> 295, one atom. `transport-shm`'s reason gains the UPDATE that the receive handoff
# belongs to a link and corrects how R3122 described the sending half: it names the link's slot
# that keeps the handoff its peer's Open message opened, what the Open handlers hand back, the
# session's field that holds the slot, the forwarder's mark of the joined link a message arrived
# on, the point where a joined link is registered with its own session, and the forwarder test
# that a slice is acknowledged to the peer of the link it arrived on. `api-compat-c` is not
# touched and is still PARTIAL beside it. READ off the census's own FAIL line, `wz citations: 295
# against a pin of 289`.
#
# R3124 -- 295 -> 216, DOWNWARD, one atom. `transport-shm` leaves PARTIAL for
# COMPLETE and takes its citations out of the census with it, the R3124 update's
# own among them: the update is appended in the same commit that grades the
# atom, so none of its anchors is ever counted here. `api-compat-c` and
# `runtime-zero-copy` are not touched and are the two PARTIAL atoms left. READ
# off the census's own FAIL line, `wz citations: 216 against a pin of 295`.
#
# R3147 -- 216 -> 20, DOWNWARD, one atom. `api-compat-c` leaves PARTIAL for
# COMPLETE and takes its citations out of the census with it, the closing
# paragraph of its reason among them: the paragraph is appended in the same
# commit that grades the atom, so none of its anchors is ever counted here.
# `runtime-zero-copy` is not touched and is the one PARTIAL atom left. READ off
# the census's own FAIL line, `wz citations: 20 against a pin of 216`.
# R3305 -- 20 -> 0, DOWNWARD, the last atom. `runtime-zero-copy` leaves PARTIAL
# for COMPLETE and takes its citations out of the census with it, the closing
# paragraph of its reason among them: the paragraph is appended in the same
# commit that grades the atom, so none of its anchors is counted here. No
# PARTIAL atom is left.
# R3450 -- 0 -> 20, an ARRIVAL. `session-close-ingress` re-enters the PARTIAL
# population (Round 3450's lifecycle decision) and brings its reason's wz
# citations with it: 18 from the body it already had, and 2 from the corrections
# the regrade paragraph makes after the review this gate's sibling demands
# (`switchboard.rs` re-counted, and the fixed-memory `SessionHost` the old
# measurement predates). READ off the census's own FAIL lines, `wz citations: 18
# against a pin of 0` and then `20 against a pin of 18`.
# R3500 -- 22 -> 24, one atom. `api-compat-rust`'s reason gains the key expression
# tree slice and cites two files for it: `keyexpr_tree.rs` (the module the slice
# built) and the differential test that holds the trees to upstream's. READ off
# the census's own FAIL line, `wz citations: 24 against a pin of 22`.
# R3503 -- 24 -> 25, one atom. `api-compat-rust`'s reason gains the shared-tree slice and cites
# `arc_tree.rs`, the file that holds it. READ off the census's own FAIL line, `wz citations: 25
# against a pin of 24`.
# R3512 -- 25 -> 26, one atom. `api-compat-rust`'s reason gains the macros crate and cites the
# test that holds its expansions to upstream's. READ off the census's own FAIL line, `wz
# citations: 26 against a pin of 25`.
# R3517 -- 26 -> 27, one atom. `api-compat-rust`'s reason gains the collections crate and cites
# the test that holds its containers to upstream's. READ off the census's own FAIL line, `wz
# citations: 27 against a pin of 26`.
# R3525 -- 27 -> 28, one atom. `api-compat-rust`'s reason gains the buffers crate and cites the
# test that holds its readers and writers to upstream's. READ off the census's own FAIL line,
# `wz citations: 28 against a pin of 27`.
# R3538 -- 28 -> 29, one atom. `api-compat-rust`'s reason gains the first slice of the protocol
# crate and cites the test that holds its core types and scouting messages to upstream's. READ
# off the census's own FAIL line, `wz citations: 29 against a pin of 28`.
# R3540 -- 29 -> 30, one atom. `api-compat-rust`'s reason gains the second slice of the protocol
# crate and cites the test that holds its extensions and zenoh messages to upstream's. READ off
# the census's own FAIL line, `wz citations: 30 against a pin of 29`.
# R3545 -- 30 -> 31, one atom. `api-compat-rust`'s reason gains the third slice of the protocol
# crate and cites the test that holds its network messages to upstream's. READ off the census's
# own FAIL line, `wz citations: 31 against a pin of 30`.
# R3560 -- 31 -> 32, one atom. `api-compat-rust`'s reason completes the protocol crate and cites
# the test that holds its transport messages to upstream's. READ off the census's own FAIL line,
# `wz citations: 32 against a pin of 31`.
# R3565 -- 32 -> 33, one atom. `api-compat-rust`'s reason gains the first slice of the codec crate
# and cites the test that holds its integers, strings and extensions to upstream's. READ off the
# census's own FAIL line, `wz citations: 33 against a pin of 32`.
# R3569 -- 33 -> 34, one atom. `api-compat-rust`'s reason gains the second slice of the codec crate
# and cites the test that holds its scouting and zenoh messages to upstream's. READ off the
# census's own FAIL line, `wz citations: 34 against a pin of 33`.
# R3575 -- 34 -> 35, one atom. `api-compat-rust`'s reason gains the third slice of the codec crate
# and cites the test that holds its network messages to upstream's. READ off the census's own
# FAIL line, `wz citations: 35 against a pin of 34`.
# R3583 -- 35 -> 36, one atom. `api-compat-rust`'s reason gains the fourth slice of the codec crate
# and cites the test that holds its transport messages and its batch to upstream's. READ off the
# census's own FAIL line, `wz citations: 36 against a pin of 35`.
# R3586 -- 36 -> 37, one atom. `api-compat-rust`'s reason gains the first slice of `zenoh-shm` and
# cites the test that holds its segments to upstream's. READ off the census's own FAIL line,
# `wz citations: 37 against a pin of 36`.
# R3590 -- 37 -> 38, one atom. `api-compat-rust`'s reason gains the second slice of `zenoh-shm` and
# cites the test that holds its metadata and watchdog to upstream's. READ off the census's own
# FAIL line, `wz citations: 38 against a pin of 37`.
# R3593 -- 38 -> 39, one atom. `api-compat-rust`'s reason gains the third slice of `zenoh-shm` and
# cites the test that holds its buffers and reader to upstream's. READ off the census's own FAIL
# line, `wz citations: 39 against a pin of 38`.
# R3614 -- 39 -> 40, one atom. `api-compat-rust`'s reason gains the fourth slice of `zenoh-shm`,
# which completes its surface, and cites the test that holds its provider and backends to
# upstream's. READ off the census's own FAIL line, `wz citations: 40 against a pin of 39`.
# R3621 -- 40 -> 42, one atom. `api-compat-rust`'s reason gains the `shared-memory` arm of the codec
# crate and cites the two tests of the second differential package that hold it to upstream's. READ
# off the census's own FAIL line, `wz citations: 42 against a pin of 40`.
# R3625 -- 42 -> 44, one atom. `api-compat-rust`'s reason gains the first slice of `zenoh-util` and
# cites the two tests that hold its time range language, its home and its logging to upstream's.
# READ off the census's own FAIL line, `wz citations: 44 against a pin of 42`.
# R3632 -- 44 -> 45, one atom. `api-compat-rust`'s reason gains the second slice of `zenoh-util`
# and cites the test that holds its library loader, its search directories and its ffi helpers to
# upstream's. READ off the census's own FAIL line, `wz citations: 45 against a pin of 44`.
# R3640 -- 45 -> 46, one atom. `api-compat-rust`'s reason gains the third slice of `zenoh-util` and
# cites the test that holds its network interface functions to upstream's. READ off the census's
# own FAIL line, `wz citations: 46 against a pin of 45`.
# R3645 -- 46 -> 47, one atom. `api-compat-rust`'s reason gains the last slice of `zenoh-util`,
# which completes its surface, and cites the test that holds its timer to upstream's. READ off the
# census's own FAIL line, `wz citations: 47 against a pin of 46`.
# R3650 -- 47 -> 48, one atom. `api-compat-rust`'s reason cites the test that runs the Windows half
# of `zenoh-util` on a Windows host. READ off the census's own FAIL line, `wz citations: 48 against
# a pin of 47`.
# R3664 -- 48 -> 51, one atom. `api-compat-rust`'s reason gains `zenoh-config`, which lands whole in
# one slice, and cites the three tests that hold its files, its keys and its types to upstream's.
# READ off the census's own FAIL line, `wz citations: 51 against a pin of 48`.
# R3673 -- 51 -> 53, one atom. `api-compat-rust`'s reason gains the first slice of `zenoh`, the top
# crate, and cites the two tests that hold its `bytes` module to upstream's, one in each differential
# package. READ off the census's own FAIL line, `wz citations: 53 against a pin of 51`.
# R3681 -- 53 -> 54, one atom. `api-compat-rust`'s reason gains the `cancellation` part of `zenoh`
# and cites the test that holds it to upstream's. READ off the census's own FAIL line, `wz
# citations: 54 against a pin of 53`.
# R3688 -- 54 -> 55, one atom. `api-compat-rust`'s reason gains the `config` part of `zenoh` and
# cites the test that holds it to upstream's. READ off the census's own FAIL line, `wz citations:
# 55 against a pin of 54`.
# R3699 -- 55 -> 56, one atom. `api-compat-rust`'s reason gains the `handlers` part of `zenoh` and
# cites the test that holds it to upstream's. READ off the census's own FAIL line, `wz citations:
# 56 against a pin of 55`.
# R3702 -- 56 -> 57, one atom. `api-compat-rust`'s reason gains the `key_expr` and `selector` parts of
# `zenoh` and cites the test that holds them to upstream's. READ off the census's own FAIL line,
# `wz citations: 57 against a pin of 56`.
# R3706 -- 57 -> 58, one atom. `api-compat-rust`'s reason gains the `sample`, `qos` and
# `timestamp_stack` parts of `zenoh` and cites the test that holds them to upstream's. READ off the
# census's own FAIL line, `wz citations: 58 against a pin of 57`.
# R3727 -- 58 -> 59, one atom. `api-compat-rust`'s reason gains the opening and closing of a session
# of `zenoh` and cites the test that holds it to upstream's. READ off the census's own FAIL line,
# `wz citations: 59 against a pin of 58`.
# R4057 -- 59 -> 62, one atom. `session-close-ingress`'s reason, graded again after D15 and D10 and
# corrected (Rounds 4044 and 4049), gains three wz citations of files its pin table already holds, so
# the table keeps its 55 pairs. READ off the census's own FAIL line, `wz citations: 62 against a pin
# of 59`.
# 62 -> 64, one atom. `session-close-ingress`'s access-control clause names the three files its
# measurement read by their crate paths, where it named a switchboard and a bare observer file; the
# observer pair are the two its later correction already cites, so the review table keeps its pairs.
# R4699 -- 64 -> 25, one atom, and PAID LATE. `api-compat-rust` departs (COMPLETE) carrying the 39
# wz citations of its reason; `session-close-ingress` keeps its 25 and AMBIGUOUS holds at 0. READ
# off the census's own FAIL line, `wz citations: 25 against a pin of 64`.
# R4738 -- 25 -> 26, one atom. `session-close-ingress`'s correction for residues (c) and (d) cites
# the declared commander's zenohd interop file, where the fixed profile's passive hold and the
# dialling side's pinned control are witnessed. READ off the census's own FAIL line, `wz citations:
# 26 against a pin of 25`.
# The D16-D18 regrade -- 26 -> 0, one atom. `session-close-ingress` departs (COMPLETE) carrying its citations, and
# no PARTIAL atom remains to cite a wz file. READ off the census's own FAIL line, `wz citations: 0
# against a pin of 26`.
PIN_WZ_CITATIONS = 0
# R2626 — 44 -> 42, and this one is worth a sentence because it HELD through
# every earlier retirement in this run (R2612, R2622). `time-hlc`'s reason is the
# first retiree carrying AMBIGUOUS citations of its own: its oldest clauses cite
# upstream by bare `pubsub.rs:328` / `tables.rs:74` forms that resolve to more
# than one tracked file. They leave with the atom. 44 - 2 = 42.
# R2641 — 42 -> 38, and this is the SECOND retiree to carry AMBIGUOUS citations
# out with it. `router-hat-router`'s reason names upstream by bare file forms
# that end-match more than one tracked wz file, so they were never graded
# against one subject; they leave with the atom. Attributed by the same
# re-insertion measurement recorded at PIN_WZ_CITATIONS. 42 - 4 = 38.
# R2668 -- 38 -> 36, and this one is worth a sentence because it HELD at R2663
# and moving it here is not an inconsistency. That round retired
# `adminspace-write`, whose reason carried ambiguous=0, so the ratchet correctly
# did not move and the entry said so. `config-mutate-runtime` carries
# ambiguous=2, so retiring it moves this pin by exactly that. Carrying the
# previous re-grade's SHAPE across would have produced a wrong pin here, which
# is why the value came from re-running `citation_audit` over the population
# without this atom rather than from the precedent.
# R2680 -- 31 -> 22, the same re-grade again, and the LARGEST single move this
# pin has made. `rest-http-bridge`'s reason is the third retiree to carry
# ambiguous citations and much the heaviest: its R311y160/y441/y501 clauses cite
# upstream's REST plugin by bare `lib.rs:358` / `lib.rs:122-136` / `json.rs:75`
# forms, and `lib.rs` and `json.rs` each end-match many tracked wz files, so
# none was ever graded against one subject. They leave with the atom.
# Attributed by the same re-insertion measurement recorded at PIN_WZ_CITATIONS,
# not carried across from a precedent's shape: 31 - 9 = 22.
# R2697 -- 22 -> 23, the first ARRIVAL this pin has recorded where every entry
# above is a departure. `session-close-ingress` is regraded COMPLETE -> PARTIAL
# (owner instruction, open-debt item 761) and re-enters the population carrying
# ONE ambiguous citation. Measured by re-running this census with the atom back
# in, exactly as the two entries above insist: the ambiguous count is a property
# of a reason's citation forms, and a precedent's arithmetic cannot be carried
# across to a different reason.
# R2703 -- 23 -> 19. `rest-sse-subscribe` departs (COMPLETE), carrying FOUR
# ambiguous citations with it: its reason cites `lib.rs`, `json.rs` and `sse.rs`
# by bare name in several places, and each end-matches many tracked wz files, so
# none was ever graded against one subject. Measured by this census with the
# atom out, not derived from the departure's citation total -- an ambiguous
# count is a property of citation FORMS and cannot be apportioned arithmetically
# from the count above it.
# R2721 -- 19 -> 18. `session-close-ingress` departs (COMPLETE) carrying the ONE
# ambiguous citation it arrived with at R2697, which is the symmetry that entry
# predicted and this one confirms. The round's own append adds no ambiguous
# form: every citation it writes is anchored `path` @ `needle`, so the whole of
# this move is the atom's arrival being run backwards. READ off the census's own
# FAIL line, as the three entries above insist.
# R2784 -- 18 -> 17. `session-unicast-accept` departs (COMPLETE) carrying ONE
# ambiguous citation, measured on its own HEAD reason with `citation_audit`
# (wz 45, ambiguous 1) rather than apportioned; the promotion's own addendum
# writes every citation anchored. READ off the census's own FAIL line,
# `ambiguous citations: 17 against a pin of 18`.
# R2812 -- 17 -> 12. `query-get` departs (COMPLETE) carrying FIVE ambiguous
# citations, measured on its own pre-grade reason with `citation_audit`
# (wz 6, ambiguous 5) rather than apportioned -- its older clauses cite
# `get.rs`, `session.rs` and `query.rs` by bare name. The promotion's addendum
# writes every citation anchored. READ off the census's own FAIL line,
# `ambiguous citations: 12 against a pin of 17`.
# R2914 -- 12 -> 10. `platform-freertos` departs (COMPLETE) carrying TWO
# ambiguous citations -- its R311y28 clauses cite `main.rs` and `lib.rs` by
# bare name. READ off
# the census's own FAIL line, `ambiguous citations: 10 against a pin of 12`.
# R2918 -- 10 -> 9. `platform-zephyr` departs (COMPLETE) carrying ONE ambiguous
# citation -- its R311y32 clauses cite `lib.rs` by bare name. READ off the
# census's own FAIL line, `ambiguous citations: 9 against a pin of 10`.
# R2972 -- 9 -> 8, and PAID LATE. R2939 re-graded `transport-qos` COMPLETE and
# it departed carrying ONE ambiguous citation, without this pin moving; the
# reds sat at HEAD because pre-push defers this gate to hosted CI. ATTRIBUTED by
# running this census at R2939's commit and its parent: `9 ambiguous` before,
# `8 ambiguous` after, and no commit since moved it.
# R2992 -- 8 -> 2. `api-compat-pico` departs (COMPLETE) carrying SIX ambiguous
# citations -- its older clauses cite `get.rs`, `session.rs`, `query.rs` and
# `lib.rs` by bare name. READ off the census's own FAIL line, `ambiguous
# citations: 2 against a pin of 8`.
# R3124 -- 2 -> 0. `transport-shm` departs (COMPLETE) carrying the TWO ambiguous
# citations that remained: the two PARTIAL atoms left cite none, which is what
# the census now reads. READ off the census's own FAIL line, `ambiguous
# citations: 0 against a pin of 2`.
# R3450 -- 0 -> 1. `session-close-ingress` re-enters PARTIAL (Round 3450)
# carrying ONE ambiguous citation (R2697 also counted one when it arrived the
# first time). READ off the census's own FAIL line, `ambiguous citations: 1
# against a pin of 0`.
# 1 -> 0. That one was the bare observer file of `session-close-ingress`'s access-control clause,
# which two crates carry; the clause now names both by path (see PIN_WZ_CITATIONS).
PIN_AMBIGUOUS = 0
# A citation no tracked file answers and the anchor gate's grammar does not
# grade either: a bare upstream basename, a path under an undeclared root-less
# segment, a zenoh-pico or zenoh-c source path. No oracle in this tree judges
# such a claim, so an arrival is something its commit wrote and names; the way
# out is the anchored `path` @ `needle` form, or an oracle that reads it.
PIN_UNJUDGED = 0


class Fatal(Exception):
    """A derivation that cannot be made. Never a silent pass."""


def tracked() -> list[str]:
    out = subprocess.run(
        ["git", "ls-files", "-z"], cwd=ROOT, capture_output=True, text=True, check=True
    ).stdout
    return [p for p in out.split("\0") if p]


def partial_atoms() -> dict[str, str]:
    """`{atom id: reason}` for every atom the inventory grades PARTIAL.

    Read from the TRACKED store rather than through `mnemosyne-cli`: the file
    is the SSOT either way and reading it keeps this gate runnable wherever
    Layer C0 runs, with no binary to install first.
    """
    try:
        data = json.loads((ROOT / STORE).read_text())
    except (OSError, ValueError) as exc:
        raise Fatal(f"the inventory store {STORE} could not be read ({exc})") from exc
    entries = data.get("inventory_entries")
    if not isinstance(entries, dict):
        raise Fatal(f"{STORE} holds no `inventory_entries` mapping.")
    out: dict[str, str] = {}
    complete = 0
    for eid, entry in entries.items():
        if eid.startswith(PRESET_PREFIX) or eid.startswith(DEBT_PREFIX):
            continue
        reason = (entry or {}).get("reason") or ""
        head = HEAD_TAG.match(reason)
        if head and head.group(1).upper() == "PARTIAL":
            out[eid] = reason
        elif head and head.group(1).upper() == "COMPLETE":
            complete += 1
    if not out and not complete:
        # R3305. An empty PARTIAL set is the END STATE of the catalog (the audit's
        # REMAINING reaches 0), so it is no longer refused by itself. What is
        # still refused is a zero that could come from a head-tag reader that
        # read nothing: the empty set is accepted only when the same reader
        # finds COMPLETE atoms, the positive control that it is reading grades.
        raise Fatal(
            "no atom is graded PARTIAL and none is graded COMPLETE either. Every "
            "axis below would report zero of zero, which reads exactly like a "
            "clean surface."
        )
    return out


def reach_partition(reasons: dict[str, str]) -> dict[str, list[str]]:
    """PARTIAL atoms split by whether an executing test reaches their code.

    The join is `atom_test_graph`'s and is not re-derived here: that module
    evaluates each `cfg` as a BOOLEAN so an `any(..)` OR-contributor does not
    count as owning shared plumbing, and resolves the gated symbol before
    looking for test references. `audit-catalog-status.sh` already trusts it
    for COMPLETE; this asks it the question nobody asked of PARTIAL.
    """
    graph = atom_test_graph.graph(atom_test_graph.catalog(str(ROOT / STORE)))
    out: dict[str, list[str]] = {"reached": [], "unreached": [], "no_symbol": []}
    for atom in sorted(reasons):
        owned, referenced = graph.get(atom, (set(), set()))
        if not owned:
            out["no_symbol"].append(atom)
        elif referenced:
            out["reached"].append(atom)
        else:
            out["unreached"].append(atom)
    return out


def resolve_citation(cited: str, paths: list[str]) -> list[str]:
    """The tracked paths a cited path can mean: the exact path when it is
    tracked, else every tracked path ending with it under a `/`.

    One answer is a wz file, none is not a wz file (`citation_audit` asks the
    upstream grammar which oracle, if any, reads it), several is ambiguity.
    `citation_audit` and `reason_review_pin_gate` both
    read a citation through this, so the two cannot disagree about what a reason
    cites.
    """
    if cited in paths:
        return [cited]
    found = [p for p in paths if p.endswith("/" + cited)]
    if found:
        return found
    # A test file cited by the path it had as `tests/<name>.rs` (frozen text cites it so) and
    # tracked now as a module of a merged executable (scripts/lib/merge_tests.py).
    return [p for p in paths if test_sources.canonical(p) == cited]


class CitationAudit(typing.NamedTuple):
    """Every citation of the audited reasons, in exactly one of four counts."""

    #: Resolves to exactly one tracked file, and is judged here.
    unique: int
    #: Ends more than one tracked path; counted, never guessed at.
    ambiguous: int
    #: No tracked file, inside a form the anchor gate resolves at the pin.
    upstream: int
    #: No tracked file and no form any oracle here reads.
    unjudged: int
    findings: list[str]


def citation_audit(reasons: dict[str, str], paths: list[str]) -> CitationAudit:
    """Each citation counted once, by which oracle judges it.

    A citation resolves when exactly one tracked path ENDS WITH the cited path.
    Several candidates is ambiguity. None means the claim is not about a wz
    file, and then the span the citation sits in decides: inside a form
    `upstream_citation_anchor_gate.resolved_spans` names, it is an upstream
    claim that gate resolves against the pin (through
    `store_reason_citation_gate`, which reads every live reason); outside all
    of them, nothing here reads it.
    """
    unique = ambiguous = upstream = unjudged = 0
    findings: list[str] = []
    for atom in sorted(reasons):
        spans = anchor_gate.resolved_spans(reasons[atom])
        for match in CITATION.finditer(reasons[atom]):
            cited, line = match.group(1), match.group(2)
            candidates = resolve_citation(cited, paths)
            if not candidates:
                start, end = match.span(1)
                if any(a <= start and end <= b for a, b in spans):
                    upstream += 1
                else:
                    unjudged += 1
                continue
            if len(candidates) > 1:
                ambiguous += 1
                continue
            unique += 1
            if line is None:
                continue
            try:
                length = len((ROOT / candidates[0]).read_text(errors="replace").split("\n"))
            except OSError:
                findings.append(
                    f"{atom}: cites `{cited}:{line}` and that tracked file cannot be read"
                )
                continue
            if int(line) > length:
                findings.append(
                    f"{atom}: cites `{cited}:{line}` and {candidates[0]} has "
                    f"{length} line(s) -- the residual points past the end of "
                    f"its own evidence."
                )
    return CitationAudit(unique, ambiguous, upstream, unjudged, findings)


def run() -> int:
    reasons = partial_atoms()
    paths = tracked()
    reach = reach_partition(reasons)
    audit = citation_audit(reasons, paths)
    findings = audit.findings

    print(
        f"depth-axis-census: {len(reasons)} atom(s) graded PARTIAL -- "
        f"{len(reach['reached'])} reached by an executing test, "
        f"{len(reach['unreached'])} owned but unreached, "
        f"{len(reach['no_symbol'])} with no symbol the derivation can own"
    )
    print(
        f"  citations: {audit.unique} resolve to one tracked wz file, "
        f"{audit.ambiguous} ambiguous, {audit.upstream} upstream in a form "
        f"store_reason_citation_gate resolves at the pin, {audit.unjudged} "
        f"that no oracle in this tree reads"
    )

    for label, actual, pin in (
        ("reached", len(reach["reached"]), PIN_REACHED),
        ("unreached", len(reach["unreached"]), PIN_UNREACHED),
        ("no-symbol", len(reach["no_symbol"]), PIN_NO_SYMBOL),
        ("wz citations", audit.unique, PIN_WZ_CITATIONS),
        ("ambiguous citations", audit.ambiguous, PIN_AMBIGUOUS),
        ("unjudged citations", audit.unjudged, PIN_UNJUDGED),
    ):
        if actual != pin:
            direction = "rose" if actual > pin else "fell"
            findings.append(
                f"{label}: {actual} against a pin of {pin} -- the count {direction}. "
                f"A pin moves in the commit that moves the measurement, and the "
                f"commit says which atom and why."
            )
    if findings:
        print("depth-axis-census: FAIL", file=sys.stderr)
        for finding in findings:
            print(f"  - {finding}", file=sys.stderr)
        return 1
    print(
        f"  {audit.unique} wz citation(s) resolve and none points past its file's end"
    )
    return 0


def selftest() -> int:
    def fail(message: str) -> int:
        print(f"depth-axis-census: SELFTEST FAIL -- {message}", file=sys.stderr)
        return 1

    # The head tag is a SLOT. A reason that DISCUSSES another grade must not be
    # read as carrying it -- the defect `inventory_kinds` records for itself.
    if HEAD_TAG.match("COMPLETE: mentions PARTIAL later").group(1) != "COMPLETE":
        return fail("the head tag was read from the wrong token")
    if HEAD_TAG.match("PARTIAL: F=x").group(1) != "PARTIAL":
        return fail("a plain PARTIAL head did not read as one")

    # ⚠ THE MATCHER CONTROL, and it is the trap this round fell into first.
    # A cited upstream path must NOT resolve onto a wz file that merely shares
    # its basename.
    # Its first segment is neither an upstream root nor a declared root-less
    # segment, so no oracle reads it either: it is UNJUDGED, not upstream.
    paths = ["crates/wz-statechart-bridge/src/lib.rs", "crates/wz-capture/src/agg.rs"]
    reasons = {"probe": "RESIDUAL vs zenoh: zenoh-config/src/lib.rs:362 differs"}
    got = citation_audit(reasons, paths)
    if (got.unique, got.upstream, got.unjudged) != (0, 0, 1) or got.findings:
        return fail(f"an upstream path resolved onto a wz file, or was graded: {got}")

    # A real wz citation resolves, and one past the end is a finding.
    real = "crates/wz-capture/src/agg.rs"
    length = len((ROOT / real).read_text(errors="replace").split("\n"))
    good = {"probe": f"RESIDUAL: see {real}:1 for the seam"}
    got = citation_audit(good, [real])
    if got.unique != 1 or got.findings:
        return fail(f"a real wz citation did not resolve cleanly: {got.findings}")
    bad = {"probe": f"RESIDUAL: see {real}:{length + 500} for the seam"}
    if not citation_audit(bad, [real]).findings:
        return fail("a citation past the end of its file produced no finding")

    # An AMBIGUOUS citation is counted, never guessed at: two tracked files
    # ending in the cited path is exactly the state the basename matcher
    # resolved by picking one.
    twin = ["crates/a/src/lib.rs", "crates/b/src/lib.rs"]
    got = citation_audit({"probe": "RESIDUAL: src/lib.rs:1"}, twin)
    if got.ambiguous != 1 or got.findings:
        return fail(f"an ambiguous citation was resolved instead of counted: {got}")

    # The extension ends the token. A dotted word whose suffix starts like an
    # extension is no citation, and a citation at the end of a sentence still
    # carries its line.
    words = "the session.close event and one [patch.crates-io] entry"
    if [m.group(0) for m in CITATION.finditer(words)]:
        return fail(f"a dotted word read as a file: {CITATION.findall(words)}")
    if [m.groups() for m in CITATION.finditer("see lib.rs:3.")] != [("lib.rs", "3")]:
        return fail("a citation ending a sentence lost its path or its line")

    # A path no tracked file answers is UPSTREAM only inside a form the anchor
    # gate resolves at the pin. The path is assembled so this tracked file
    # writes no upstream path of its own (the anchor gate scans it).
    rooted = "/".join((anchor_gate.UPSTREAM_ROOTS[0], "probe", "src", "seam.rs"))
    anchored = {"probe": f"RESIDUAL: `{rooted}` @ `fn seam(` differs"}
    got = citation_audit(anchored, paths)
    if (got.unique, got.ambiguous, got.upstream, got.unjudged) != (0, 0, 1, 0):
        return fail(f"an anchored upstream citation was not counted as upstream: {got}")
    basename = {"probe": "RESIDUAL: upstream's " + "seam" + ".rs differs"}
    got = citation_audit(basename, paths)
    if (got.upstream, got.unjudged) != (0, 1):
        return fail(f"a bare basename no oracle reads was counted as upstream: {got}")

    print("depth-axis-census: selftest OK (10 derivations driven)")
    return 0


def main() -> int:
    parser = argparse.ArgumentParser(
        description="what the PARTIAL grades say, as numbers rather than a sentence"
    )
    parser.add_argument("--selftest", action="store_true", help="drive each derivation")
    args = parser.parse_args()
    if args.selftest:
        return selftest()
    try:
        return run()
    except Fatal as exc:
        print(f"depth-axis-census: FAIL -- {exc}", file=sys.stderr)
        return 1


if __name__ == "__main__":
    import tool_memory

    tool_memory.hold(__file__)
    raise SystemExit(main())

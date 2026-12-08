#!/usr/bin/env python3
# SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
# SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
"""R311y879 (no register item) — the NARROW VLE READ census.

Closes a defect found in its own round rather than a listed store item. The
open-debt numbers it touches live in the unregistered half of the register:
335 was the `weight` MISMATCH it carried (CLOSED R311y880), and 338 is the axis
it does NOT reach — nothing re-checks an ADJUDICATED verdict against upstream
after it is written, so a row can be right the day it lands and wrong after a
version bump without anything saying so.

R311y880 also refuted this file's own stated reason for carrying 335. The row
said closing it "needs an SCE capability or a different codegen model, not an
scxml retype", because SCE derives the read width from the storage type and
there is no wide-read/narrow-store form to declare. Both halves of that are
true and the conclusion still did not follow: the scxml declares the WIRE
width, and the value width belongs at the consumer boundary, so retyping the
field `uint64` and truncating once by name
(`wire_const::linkstate_weight_from_wire`) is exactly upstream's own model —
`uint_impl!(u16)` reads a full ZInt and casts. An adjudication's REASON can be
wrong in a direction that shuts a door (open-debt item 47), and this is the
instance that was written down inside the gate meant to prevent it.

## The class this exists for

A zint field whose value type is narrower than `u64` can be read two ways, and
upstream picks between them PER FIELD:

    Zenoh080Bounded<uN>   REFUSES a value that does not fit  (zenoh-codec/src/
                          core/zint.rs, `zint_impl_codec!`: `if (x & !MAX) != 0
                          { return Err(DidntRead) }`)
    Zenoh080 (plain)      TRUNCATES it                       (same file,
                          `uint_impl!`: `let x: u64 = self.read(reader)?;
                          Ok(x as $uint)`)

wz has exactly one reader of each shape (`SpanCursor::vle_u16` refuses,
`SpanCursor::vle_u16_truncated` truncates; `SceCursor::read_vle_uN` refuses),
and picking the wrong one is not a rendering nicety:

  * refuse where upstream truncates -> wz answers `Err` on a message the whole
    network reads to the end. In `parse_inbound_consuming` an `Err` consumes
    nothing, so the batch walk STOPS and every message behind it is lost.
  * truncate-less where upstream truncates -> wz reports a value no peer
    computes, and when the field SELECTS behaviour (the OAM id selects the
    linkstate body walk) wz acts differently from every conforming peer.

## Why a gate rather than care

The class has leaked three times, each found by hand and none by a test:

    R311y597  `weight` read narrow; upstream reads it plain    (fixed R311y880)
    R311y878  transport OAM `id` read narrow; upstream plain   (fixed R311y879)
    R311y879  network OAM `id` read wide, never truncated      (fixed R311y879)

Nothing compared wz's reader choice against upstream's codec choice, so the
fourth instance would have been found by hand too. This census is the
comparison: every narrow VLE read in wz-owned Rust must appear in ADJUDICATED
below with the upstream codec that decides it.

## What it pins, and what it does not

It pins the SET, not a count -- a count moves for two different reasons and
says which neither. A site that is absent from the table is a narrow read
nobody adjudicated; a table row with no site is an adjudication that has
outlived its code (the shape debt item 47 names). Both are FAIL.

It does NOT decide whether an entry's verdict is TRUE. `MISMATCH` rows are
carried deliberately, the same way `KNOWN_DIVERGENCES` carries pico's, so this
gate is green while the disagreement stays named. Whether wz should agree is a
round's judgement, not a scan's.

`vle_u16_truncated` is deliberately NOT censused: it reads `read_vle_u64` and
narrows afterwards, which is upstream's plain shape, so it is not a narrow
read. That is also why adding a truncating site never needs a table edit --
the gate is asked about the reader that can REFUSE.
"""

from __future__ import annotations

import re
import subprocess
import sys
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
import rust_comments  # noqa: E402

ROOT = Path(__file__).resolve().parents[2]

# The trees whose Rust wz owns the reader choice in. `vendor/` is excluded
# because SCE's runtime is where `read_vle_uN` is DEFINED -- a definition is
# not a field, and wz does not choose there.
TREES = ("crates", "out")

# R2039 (open-debt item 343) — the widths are DERIVED, not spelled.
#
# `read_vle_u16(` / `.vle_u32(` / ... — every reader that can answer
# `VleWidthOverflow`. The list used to be written by hand as `8|16|32`, which
# is item 327's shape arriving in a second census: a reader at a width nobody
# thought of is invisible, and this gate reports OK over it. It had already
# rotted in the way a hand-written list does — `vle_u8` names no reader in this
# tree and never has, so one third of the alternation could not match anything.
#
# `u64` is excluded by the rule rather than by an exemption: nothing is
# narrower than the wire's own maximum, so a read into it cannot overflow.
WIDTH_DECL = re.compile(r"\bfn\s+(?:read_)?vle_u(\d+)\s*\(")
"""A cursor reader's DECLARATION, which is where a width enters this tree.

Anchored on `(` immediately after the digits on purpose: `vle_u16_truncated` is
a reader that TRUNCATES, and a truncating read has no upstream question to
adjudicate. Sweeping it in would put a row in this census that nothing can
answer.
"""


def narrow_widths(src: str) -> list[str]:
    """Every width `src` declares a narrow reader for, widest last."""
    found = sorted({w for w in WIDTH_DECL.findall(src) if int(w) < 64}, key=int)
    return [str(w) for w in found]


def call_pattern(widths: list[str]) -> re.Pattern[str]:
    """The read pattern for `widths`, or a hard failure.

    Raising rather than returning something harmless: an empty alternation
    would match nothing and this census would report a clean sweep over a tree
    it never looked at. That is the failure item 343 is about, and it must not
    be reachable through the repair for it.
    """
    if not widths:
        raise SystemExit(
            "narrow-vle: no narrow VLE reader is declared anywhere in the "
            "censused trees -- the derivation is dead and this census would "
            "report OK without having looked"
        )
    alt = "|".join(widths)
    return re.compile(
        rf"\b(?:self\.cur\.|cursor\.|c\.)?(read_vle_u(?:{alt})|vle_u(?:{alt}))\("
    )
ARG = re.compile(r"\(\s*\"([^\"]+)\"")
FN = re.compile(r"^\s*(?:pub(?:\([^)]*\))?\s+)?(?:const\s+|async\s+|unsafe\s+)*fn\s+([A-Za-z0-9_]+)")


def enclosing_fns(src: str) -> list[str]:
    """The function each line of `src` lies in, one name per line, "" outside every function.

    Read by brace depth over the text with its comments and literal bodies blanked, so a brace
    in `format!("{x}")`, in `'{'` or in a comment moves no scope. A function's body is the
    first `{` of its signature's own level, outside its parentheses, brackets and angle
    brackets (a const generic `{ N }` in a return type is not the body); a `;` at that level
    ends a declaration that has none. The header lines of a function are its own, and a
    function declared inside another one (a local `impl` the generated readers declare before
    a read) ends where its body does, so what follows it is the outer function's again.
    Taking the last `fn` line seen instead put a generated read after such a local `fn judge`
    under `judge`.
    """
    out: list[str] = []
    stack: list[tuple[str, int]] = []  # (function, brace depth its body opened at)
    pending: tuple[str, int] | None = None  # (function, nesting its signature began at)
    depth = nest = angle = 0
    for line in rust_comments.strip_comments(src, blank_literals=True).splitlines():
        top = stack[-1][0] if stack else ""
        opened = ""
        m = FN.match(line)
        if m:
            pending = (m.group(1), nest)
            angle = 0
        header = pending[0] if pending else ""
        for i, ch in enumerate(line):
            if ch in "([":
                nest += 1
            elif ch in ")]":
                nest -= 1
            elif pending and ch == "<":
                angle += 1
            elif pending and ch == ">" and line[i - 1 : i] != "-":
                angle -= 1
            elif ch == "{":
                depth += 1
                if pending and nest == pending[1] and angle <= 0:
                    stack.append((pending[0], depth))
                    opened = pending[0]
                    pending = None
            elif ch == "}":
                if stack and stack[-1][1] == depth:
                    stack.pop()
                depth -= 1
            elif ch == ";" and pending and nest == pending[1] and angle <= 0:
                pending = None
        out.append(opened or header or top)
    return out

# site key -> (verdict, why). The key is `<path>::<enclosing fn>::<field>`:
# a path and a NAME, never a line number, because a line number goes stale on
# an edit that changes nothing this gate is about.
#
# verdict is what UPSTREAM does, not what wz does:
#   REFUSE    upstream reads it through `Zenoh080Bounded<uN>` -- a narrow read
#             is the faithful one.
#   MISMATCH  upstream reads it plain (truncating) and wz still reads it
#             narrow. Carried, named, and owed to a register item.
ADJUDICATED: dict[str, tuple[str, str]] = {
    "crates/wz-session-core/src/dissect.rs::vle_u16::": (
        "REFUSE",
        "the PRIMITIVE, not a field: `SpanCursor::vle_u16` is the refusing "
        "reader itself, called for a key expression's scope (`walk_wireexpr` "
        "below), the field upstream reads as `Zenoh080Bounded<ExprId>`.",
    ),
    # A key expression's scope and a request's id. Upstream reads both bounded
    # (`commons/zenoh-codec/src/core/wire_expr.rs` @
    # `let zodec = Zenoh080Bounded::<ExprId>::new();`, and
    # `commons/zenoh-codec/src/network/request.rs` @
    # `let id: RequestId = bodec.read(&mut *reader)?;` with the response and
    # response-final readers alike), so a value past `ExprId` / `RequestId` is
    # `DidntRead` there, and the narrow reads below are the faithful ones.
    "crates/wz-session-core/src/dissect.rs::walk_wireexpr::id": (
        "REFUSE",
        "a key expression's scope, `Zenoh080Bounded::<ExprId>` upstream: a "
        "varint past u16 is `DidntRead` there, so the walk halts where "
        "upstream stops reading the batch.",
    ),
    "crates/wz-session-core/src/dissect.rs::walk_request::rid": (
        "REFUSE",
        "a Request's id, `Zenoh080Bounded::<RequestId>` upstream (u32).",
    ),
    "crates/wz-session-core/src/dissect.rs::walk_response::request_id": (
        "REFUSE",
        "a Response's request id, `Zenoh080Bounded::<RequestId>` upstream.",
    ),
    "crates/wz-session-core/src/dissect.rs::walk_response_final::request_id": (
        "REFUSE",
        "a ResponseFinal's request id, `Zenoh080Bounded::<RequestId>` upstream.",
    ),
    "crates/wz-session-core/src/dissect.rs::head_keyexpr::rid": (
        "REFUSE",
        "the same request id `walk_request` / `walk_response` read, skipped "
        "to reach the key expression; refused at the same width.",
    ),
    "out/wz-codecs/wireexpr_local.rs::read_into::": (
        "REFUSE",
        "the generated sibling of `walk_wireexpr`'s `id`: the scope is "
        "`Zenoh080Bounded::<ExprId>` upstream.",
    ),
    "out/wz-codecs/wireexpr_nonlocal.rs::read_into::": (
        "REFUSE",
        "as `wireexpr_local.rs`: the other mapping arm of the same scope.",
    ),
    "out/wz-codecs/request.rs::read_into::": (
        "REFUSE",
        "the generated sibling of `walk_request`'s `rid`: "
        "`Zenoh080Bounded::<RequestId>` upstream.",
    ),
    "out/wz-codecs/request.rs::read_with::": (
        "REFUSE",
        "the same field as `read_into` above, read where a chain hook drives "
        "the decode.",
    ),
    "out/wz-codecs/response.rs::read_into::": (
        "REFUSE",
        "the generated sibling of `walk_response`'s `request_id`.",
    ),
    "out/wz-codecs/response.rs::read_with::": (
        "REFUSE",
        "the same field as `read_into` above, read where a chain hook drives "
        "the decode.",
    ),
    "out/wz-codecs/response_final.rs::read_into::": (
        "REFUSE",
        "the generated sibling of `walk_response_final`'s `request_id`.",
    ),
    "out/wz-codecs/response_final.rs::read_with::": (
        "REFUSE",
        "the same field as `read_into` above, read where a chain hook drives "
        "the decode.",
    ),
    "crates/wz-session-core/src/dissect.rs::vle_u32::": (
        "REFUSE",
        "the PRIMITIVE, as above -- `SpanCursor::vle_u32`.",
    ),
    "crates/wz-session-core/src/dissect.rs::walk_encoding::packed_id": (
        "REFUSE",
        "`Encoding.id` is written AND read through `Zenoh080Bounded::<u32>` "
        "(zenoh-codec/src/core/encoding.rs:47 and :64-65), so upstream itself "
        "answers `DidntRead` on a value past u32. The narrow read is right "
        "here, and this row is the CONTROL that keeps the gate from reading "
        "as `every narrow read is a bug`.",
    ),
    # The generated rows below read in `decode_into`. Since the SCE pin 07cb8c5020
    # (the one-pass lent decode, R4249) a codec reads the frame once there, into
    # whatever the profile stores, and `store_into` reads nothing of its own; the
    # `store_into` rows the two-pass decode needed left with it (R4253). Since the codec tree
    # was regenerated with cold entry points the read is in `read_into`, and in `read_with`
    # where a chain hook drives it; `decode_into` reads nothing of its own.
    "out/wz-codecs/encoding.rs::read_into::": (
        "REFUSE",
        "the generated sibling of `walk_encoding` above, and correct for the "
        "same reason: upstream's `Encoding` codec is `Zenoh080Bounded::<u32>` "
        "on both sides.",
    ),
    # The sliced Put payload (item 852 follow-on, R3009). Read at the pinned
    # upstream: `Zenoh080Sliced::<u32>` holds a `Zenoh080Bounded::<u32>` and
    # reads BOTH the slice count (`let num: usize = self.codec.read(..)`) and
    # each kind (`let kind: u8 = self.codec.read(..)`) through it
    # (`commons/zenoh-codec/src/core/zbuf.rs` @
    # `impl<R> RCodec<ZBuf, &mut R> for Zenoh080Sliced<$bound>`), and
    # `Zenoh080Bounded<u32>` answers `DidntRead` on a varint past u32
    # (`commons/zenoh-codec/src/core/zint.rs` @
    # `macro_rules! zint_impl_codec {`). The kind is then narrowed to its low byte by the
    # `as` in that macro, which the host does with `put_payload::slice_kind`;
    # the REFUSAL, which is what this census asks about, is at 32 bits.
    "crates/wz-session-core/src/dissect.rs::walk_msg_put::slice_count": (
        "REFUSE",
        "the slice count, read at `Zenoh080Bounded::<u32>` upstream "
        "(`zbuf.rs` `let num: usize = self.codec.read(..)`): a varint past "
        "u32 is `DidntRead` there too.",
    ),
    "crates/wz-session-core/src/dissect.rs::walk_zbuf_slice::kind": (
        "REFUSE",
        "a slice's kind, read at `Zenoh080Bounded::<u32>` upstream "
        "(`zbuf.rs` `let kind: u8 = self.codec.read(..)`): a varint past "
        "u32 is refused there, and only then is the value cut to a byte.",
    ),
    "out/wz-codecs/msg_put.rs::read_into::": (
        "REFUSE",
        "the generated sibling of `walk_msg_put`'s `slice_count`, correct for "
        "the same reason: the count is `Zenoh080Bounded::<u32>` upstream.",
    ),
    "out/wz-codecs/msg_put.rs::read_with::": (
        "REFUSE",
        "the same field as `read_into` above, read where a chain hook drives "
        "the decode.",
    ),
    "out/wz-codecs/zbuf_slice.rs::read_into::": (
        "REFUSE",
        "the generated sibling of `walk_zbuf_slice`'s `kind`, correct for the "
        "same reason: the kind is `Zenoh080Bounded::<u32>` upstream.",
    ),
    # The sliced Query value (R3045). The value of a Query that follows the
    # shared-memory marker is read by the same `Zenoh080Sliced::<u32>` the Put's
    # payload is (`commons/zenoh-codec/src/zenoh/mod.rs` @
    # `let codec = Zenoh080Sliced::<u32>::new(true);`), so its slice count is the
    # same `Zenoh080Bounded::<u32>` read as the Put's, above.
    "crates/wz-session-core/src/dissect.rs::walk_query_sliced_value::slice_count": (
        "REFUSE",
        "the dissector's walk of the same slice count (R3046), read at "
        "`Zenoh080Bounded::<u32>` upstream as `walk_msg_put`'s is: a varint "
        "past u32 is `DidntRead` there too.",
    ),
    "out/wz-codecs/query_value_zbuf.rs::read_into::": (
        "REFUSE",
        "the Query value's slice count, the sibling of `msg_put.rs`'s above: "
        "`ValueType`'s reader hands its payload to `Zenoh080Sliced::<u32>`, "
        "whose count is `Zenoh080Bounded::<u32>`, so a varint past u32 is "
        "`DidntRead` upstream too.",
    ),
    "out/wz-codecs/query_value_zbuf.rs::read::": (
        "REFUSE",
        "the same field as `read_into` above, in the one body every read of "
        "the view runs: `read_with` hands its hook's read to it (SCE ADR 0195).",
    ),
    # The extension admission's readers (`ext_admit.rs`): each reads a field of a
    # declared extension's body to judge that the body holds it, as upstream's codec reads it.
    "crates/wz-session-core/src/ext_admit.rs::read_wire_expr::": (
        "REFUSE",
        "an undeclaration's scope, `Zenoh080Bounded::<ExprId>` upstream, as "
        "`walk_wireexpr`'s "
        "(`commons/zenoh-codec/src/core/wire_expr.rs` @ `let scope: ExprId = zodec.read(&mut *reader)?;`).",
    ),
    "crates/wz-session-core/src/ext_admit.rs::read_encoding::": (
        "REFUSE",
        "a Query value's encoding id, `Zenoh080Bounded::<u32>` upstream on both "
        "sides, as `walk_encoding`'s `packed_id` above.",
    ),
}


KEPT_WITHOUT_CALLER: dict[str, str] = {}
"""R2040 (open-debt item 344) — readers KEPT ON PURPOSE with nothing calling
them.

# What this stops, and why the census alone did not

Deleting one of these already reds the census: the `ADJUDICATED` row becomes an
adjudication outliving its code. Measured this round rather than assumed, by
deleting `vle_u16` and running it.

⚠ AND THE MESSAGE RATIFIED THE DELETION. It said "delete the row in the commit
that removed the read", which is right for a FIELD whose read genuinely went
away and wrong for a primitive somebody kept deliberately: it tells the person
how to FINISH the removal rather than what they are about to lose. Item 344 is
about exactly that reader -- "a primitive with no subject is what a later round
deletes without reading why".

# Both directions, so the claim cannot rot

A key here must be a reader with NO call site outside its own body. The day a
field selects it, the claim stops being true and this gate says so -- the entry
is then deleted because it was ANSWERED, not because it was in the way.
"""

CALLER = re.compile(r"\b(?:self\.cur\.|cursor\.|c\.)?((?:read_)?vle_u\d+)\(")
"""A call, with the reader's WHOLE name captured.

⚠ The `read_` prefix is part of the identity, not decoration. `vle_u16` is the
`SpanCursor` method this census adjudicates; `read_vle_u16` is the inner
cursor's primitive that the method's own body calls. Folding the prefix into an
optional group made the body's line read as a call to the method it defines --
found by mutating this file rather than by reading it, because the one place
that line appears today is inside that method, where the enclosing-function
guard hid it.
"""


def callers_outside(name: str, sources: list[tuple[str, str]]) -> list[str]:
    """`<path>:<line>` for every call to `name` that is not inside its own body.

    The reader's own definition calls the cursor primitive underneath it, so a
    naive count is never zero; the enclosing function is what separates a
    definition from a use.
    """
    out: list[str] = []
    for rel, src in sources:
        lines = src.splitlines()
        for lineno, (line, enclosing) in enumerate(zip(lines, enclosing_fns(src)), start=1):
            stripped = line.lstrip()
            if stripped.startswith("//") or enclosing == name:
                continue
            for hit in CALLER.finditer(line):
                if hit.group(1) == name:
                    out.append(f"{rel}:{lineno}")
    return out


def tracked_rust() -> list[Path]:
    """Every tracked `.rs` under the censused trees, per git.

    git rather than a glob so a build artifact or an untracked scratch file
    can never join the population -- the same reason the exclusion-integrity
    axis reads the VCS instead of the filesystem.
    """
    cmd = ["git", "-C", str(ROOT), "ls-files", "--", *(f"{t}/**/*.rs" for t in TREES)]
    proc = subprocess.run(cmd, capture_output=True, text=True, check=False)
    if proc.returncode != 0:
        raise RuntimeError(
            f"`git ls-files` failed (rc={proc.returncode}): "
            f"{proc.stderr.strip() or '<no stderr>'}"
        )
    return [ROOT / line for line in proc.stdout.splitlines() if line]


def census_text(rel: str, src: str, widths: list[str]) -> dict[str, str]:
    """site key -> `<path>:<line>`, over ONE source's text.

    Split out of [`census`] at R2039 so `--selftest` can drive the detector
    against a fixture. A gate whose recogniser can only be exercised by the
    tree it guards has no way to show it still recognises anything once that
    tree stops producing findings — which is open-debt item 343 exactly.
    """
    call_re = call_pattern(widths)
    found: dict[str, str] = {}
    lines = src.splitlines()
    for lineno, (line, enclosing) in enumerate(zip(lines, enclosing_fns(src)), start=1):
        # A doc comment naming the reader is prose about it, not a read.
        stripped = line.lstrip()
        if stripped.startswith("//"):
            continue
        call = call_re.search(line)
        if not call:
            continue
        arg = ARG.search(line, call.end() - 1)
        field = arg.group(1) if arg else ""
        found.setdefault(f"{rel}::{enclosing}::{field}", f"{rel}:{lineno}")
    return found


def census(paths: list[Path]) -> dict[str, str]:
    """site key -> `<path>:<line>`, for every narrow VLE read found."""
    sources = [(p.relative_to(ROOT).as_posix(), p.read_text()) for p in paths]
    # THE WIDTHS COME FROM THE SAME TREES THE READS DO, so a reader added in
    # one of them is visible in all of them on the same commit.
    widths: set[str] = set()
    for _, src in sources:
        widths.update(narrow_widths(src))
    found: dict[str, str] = {}
    for rel, src in sources:
        found.update(census_text(rel, src, sorted(widths, key=int)))
    return found


def selftest() -> int:
    """R2039 (debt-narrow-vle-selftest) — prove the DETECTOR still detects.

    # Why a census with nothing to report needs this

    Open-debt item 343: R311y880 paid off the last `MISMATCH`, so this gate now
    reports `0 carried as MISMATCH` — and a census that has stopped looking
    reports the same thing. The live population cannot tell the two apart,
    because the whole point of the repair was to empty it.

    A total blackout does fail already: with `found` empty, every `ADJUDICATED`
    row becomes an "adjudication that outlives its code" failure. What has no
    witness is PARTIAL blindness — a narrow read in a shape the pattern cannot
    see — and that is the one a new reader actually produces.

    So the detector is exercised against fixtures rather than against the tree,
    the way `verdict_leg_mutation.py --selftest` is for the same reason one gate
    over. Each case names what would be true if it were removed.
    """
    # The readers this tree declares, as `dissect.rs` declares them. Supplied
    # to every case because the real census pools widths across the censused
    # TREES rather than reading them out of the file it is scanning -- a
    # fixture that carried only its own call would derive an empty width set
    # and prove nothing.
    DECLS = (
        "    pub fn vle_u64(&mut self, name: &'static str) {}\n"
        "    pub fn vle_u16(&mut self, name: &'static str) {}\n"
        "    pub fn vle_u16_truncated(&mut self, name: &'static str) {}\n"
        "    pub fn vle_u32(&mut self, name: &'static str) {}\n"
    )
    cases: list[tuple[str, str, set[str]]] = [
        (
            "an ordinary narrow read is SEEN",
            'fn walk_encoding(c: &mut C) {\n    c.vle_u32("packed_id")?;\n}\n',
            {"fx.rs::walk_encoding::packed_id"},
        ),
        (
            "the `read_` spelling is seen too",
            'fn walk_x(c: &mut C) {\n    self.cur.read_vle_u16("id")?;\n}\n',
            {"fx.rs::walk_x::id"},
        ),
        (
            "a TRUNCATING reader is NOT a narrow read -- it cannot answer "
            "`VleWidthOverflow`, so claiming it would put a row in this census "
            "that has no upstream question to adjudicate",
            'fn walk_y(c: &mut C) {\n    c.vle_u16_truncated("weight")?;\n}\n',
            set(),
        ),
        (
            "prose about a reader is not a read",
            'fn walk_z(c: &mut C) {\n    // c.vle_u32("nope")\n}\n',
            set(),
        ),
        (
            "A WIDTH THIS TREE GAINS LATER IS SEEN. The pattern used to spell "
            "its widths by hand, so a reader at any other width was invisible "
            "and this gate stayed green over it -- item 327's shape, one census "
            "across",
            'fn vle_u24(&mut self, name: &str) {}\n'
            'fn walk_w(c: &mut C) {\n    c.vle_u24("hop")?;\n}\n',
            # BOTH keys, and the second one is not an accident: a reader's own
            # DECLARATION is a row in this census by design -- `ADJUDICATED`
            # carries `vle_u16` and `vle_u32` as "the PRIMITIVE, not a field"
            # precisely so a reader cannot enter the tree without someone
            # naming what upstream does at that width.
            {"fx.rs::vle_u24::", "fx.rs::walk_w::hop"},
        ),
        (
            "a function declared INSIDE another one ends where its body does: the read after "
            "a local `fn judge` is the outer function's, as the generated readers lay it out",
            "fn read_with(cursor: &mut C) -> Self {\n"
            "    impl Judge for Noted {\n"
            "        fn judge(&mut self) {\n"
            "            self.n.note();\n"
            "        }\n"
            "    }\n"
            "    let n = cursor.read_vle_u32();\n"
            "    Self { n }\n"
            "}\n",
            {"fx.rs::read_with::"},
        ),
        (
            "a brace in a literal or a comment moves no scope",
            "fn walk_v(c: &mut C) {\n"
            "    let s = format!(\"}}\");\n"
            "    let t = '}'; // }\n"
            "    c.vle_u16(\"depth\")?;\n"
            "}\n",
            {"fx.rs::walk_v::depth"},
        ),
        (
            "a const generic in the signature is not the body",
            "fn walk_g(c: &mut C) -> Bounded<u8, { usize::MAX }> {\n"
            "    c.vle_u32(\"len\")?;\n"
            "}\n",
            {"fx.rs::walk_g::len"},
        ),
    ]
    failed = False
    for name, src, want in cases:
        # ⚠ The widths are pooled over DECLS + the case, exactly as `census`
        # pools them over the trees; the keys come from the case alone, so a
        # declaration cannot masquerade as a read.
        widths = narrow_widths(DECLS + src)
        got = set(census_text("fx.rs", src, widths))
        if got != want:
            failed = True
            print(f"  narrow-vle SELFTEST FAIL: {name}\n    want {sorted(want)}\n    got  {sorted(got)}")
    if failed:
        return 1
    print(f"  narrow-vle selftest: {len(cases)} detector case(s) hold")
    return 0


def main() -> int:
    if "--selftest" in sys.argv[1:]:
        return selftest()
    try:
        paths = tracked_rust()
    except RuntimeError as e:
        print(f"  narrow-vle FAIL: {e}", file=sys.stderr)
        return 1
    if not paths:
        # A census that measured nothing must never read as a census that
        # found nothing.
        print("  narrow-vle FAIL: no tracked Rust under " + ", ".join(TREES), file=sys.stderr)
        return 1

    found = census(paths)
    failed = False

    for key in sorted(found.keys() - ADJUDICATED.keys()):
        failed = True
        print(
            f"  narrow-vle FAIL: {found[key]} reads a zint into a narrow type "
            f"and nothing says whether upstream refuses or truncates there.\n"
            f"    Read the field's upstream codec: `Zenoh080Bounded<uN>` means "
            f"the narrow read is right, plain `Zenoh080` means it truncates and "
            f"a narrow read stops a batch walk on a message the network "
            f"delivers. Then add `{key}` to ADJUDICATED in {Path(__file__).name}."
        )

    for key in sorted(ADJUDICATED.keys() - found.keys()):
        failed = True
        # Round 2040 (item 344) — a reader KEPT ON PURPOSE gets a different
        # sentence. The one below tells a person how to finish removing a read
        # that genuinely went away; said over a deliberately-kept primitive it
        # would ratify the very deletion this entry exists to question.
        if key in KEPT_WITHOUT_CALLER:
            print(
                f"  narrow-vle FAIL: `{key}` is gone, and it was KEPT ON "
                f"PURPOSE with nothing calling it:\n    {KEPT_WITHOUT_CALLER[key]}\n"
                f"    If that reasoning no longer holds, say so and remove BOTH "
                f"this row and its KEPT_WITHOUT_CALLER entry. If it was removed "
                f"for having no caller, that is the thing the entry is about."
            )
            continue
        print(
            f"  narrow-vle FAIL: ADJUDICATED names `{key}`, which no longer "
            f"exists. An adjudication that outlives its code is the shape "
            f"open-debt item 47 is about — delete the row in the commit that "
            f"removed the read."
        )

    # Round 2040 (item 344) — AND THE CLAIM MUST STILL BE TRUE. A reader that
    # has gained a caller is no longer being kept for a field that has not
    # arrived; the field arrived. Deleting the entry then is an ANSWER rather
    # than a tidy-up, and this is what makes the difference legible.
    sources = [(p.relative_to(ROOT).as_posix(), p.read_text()) for p in paths]
    for key, why in sorted(KEPT_WITHOUT_CALLER.items()):
        if key not in ADJUDICATED:
            failed = True
            print(
                f"  narrow-vle FAIL: `{key}` is kept without a caller and is "
                f"not adjudicated -- a reader nothing calls still has to say "
                f"what upstream does at its width"
            )
        reader = key.rsplit("::", 2)[1]
        callers = callers_outside(reader, sources)
        if callers:
            failed = True
            print(
                f"  narrow-vle FAIL: `{reader}` is declared as kept WITHOUT a "
                f"caller, and it now has {len(callers)}: {', '.join(callers[:3])}. "
                f"The reason recorded for keeping it was: {why}\n"
                f"    Delete the KEPT_WITHOUT_CALLER entry -- the field it was "
                f"waiting for has arrived, which is the entry being answered "
                f"rather than the entry being wrong."
            )

    if failed:
        return 1

    mismatches = sorted(k for k, (v, _) in ADJUDICATED.items() if v == "MISMATCH")
    print(
        f"  narrow-vle: {len(found)} narrow zint read(s), every one adjudicated "
        f"against its upstream codec ({len(mismatches)} carried as MISMATCH)"
    )
    return 0


if __name__ == "__main__":
    sys.exit(main())

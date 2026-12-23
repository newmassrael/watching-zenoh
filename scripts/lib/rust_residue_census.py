#!/usr/bin/env python3
# SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
# SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
"""R4837 (no register item) -- lane D8's census of the Rust-only residue of a C
ABI library (docs/design/rust-only-residue.md, sections 1.2 and 3).

Written on the store at Round 4837 and filed with the round that lands D8.0. The
design's acceptance is read by this one rule on the base (M0) and after every
step, so a step's figure and M0's are the same measurement.

THE READING. The image's line-annotated disassembly (objdump -d -l -C
--no-show-raw-insn). Each instruction's size is the distance to the next one in
the same body (the last instruction of a body counts 0, on every reading alike).
Each instruction has:
  - its innermost line: the last source line objdump printed before it;
  - its owner: the last line before it in the same body that is not the
    standard library's (/rustc/...), so code inlined from core is charged to
    the wz line that inlined it;
  - its inlined function: the last "name():" line before it in the same body.

THE CLASSES (the design's table of 1.2):
  bounds          innermost line in core/src/slice/index.rs, or in
                  core/src/array with an inlined function named *index*;
                  split by owner: generated (out/) or not.
  bounds sites    a call or jmp to panic_bounds_check, slice_index_fail,
                  slice_{start,end}_index_len_fail, slice_index_order_fail,
                  len_mismatch_fail or slice_error_fail; wz-owned when the
                  owner is under crates/ (not out/) or vendor/.
  cells           innermost line in core/src/cell.rs; a borrow flag when the
                  inlined function's name says borrow/Borrow.
  RefCell         bodies whose name holds core::cell::RefCell<.
  drop bodies     bodies named drop_in_place, drop_glue, <T as Drop>::drop or
                  bounded::drop_row; D8's list is the row and door types of the
                  design's 2.3 (D8_DROP_TYPES).
  drop inlined    an instruction whose inlined function is one of those names;
                  the doors' and declarations' share is owned by wz-capi-pico,
                  wz-capi-port, wz-ext-pubsub, or session_tables.rs,
                  row_callback.rs, row_link.rs.
  panic and fmt   bodies of core::fmt, core::panicking and the *_fail bodies,
                  and wz's fmt::Write impls; inlined: innermost line in
                  core/src/fmt or core/src/panic*.
Instructions inside a drop body or a panic/fmt body are counted to that body
only, not to the inlined classes.

  together        bounds (not generated) + D8's drop list + the doors' and
                  declarations' inlined drop + core::str::slice_error_fail_rt.

THE VERDICT (--compare). Each step: no row of ROWS above M0. With --final, the
design's floors of section 3 (A2) for the cell named by --case as well. Exit 0
pass, 1 fail, 2 a reading that is not a line-annotated disassembly (no
instruction, or no standard-library line: objdump ran without -l, or the image
was stripped, or objdump did not run).

Usage:
    python3 scripts/lib/rust_residue_census.py --image LIB.so [--json OUT]
    python3 scripts/lib/rust_residue_census.py --disassembly DIS.txt [--json OUT]
    python3 scripts/lib/rust_residue_census.py --compare M0.json NOW.json \
        --case api|client [--final]
    python3 scripts/lib/rust_residue_census.py --selftest
"""

from __future__ import annotations

import argparse
import json
import re
import subprocess
import sys
from collections import Counter
from typing import Iterable

FUNC = re.compile(r"^[0-9a-f]{8,} <(.*)>:$")
INSN = re.compile(r"^\s+([0-9a-f]+):\t(.*)$")
LINE = re.compile(r"^(\S+\.rs):(\d+)(?: \(discriminator \d+\))?$")
TARGET = re.compile(r"\b(?:call|jmp)q?\s+[0-9a-f]+\s+<([^>+]+)")
RUST_STD = re.compile(r"^/rustc/[0-9a-f]+/library/")

PANIC_BOUNDS = re.compile(
    r"panic_bounds_check|slice_index_fail|slice_(?:start|end)_index_len_fail"
    r"|slice_index_order_fail|len_mismatch_fail|slice_error_fail"
)
DROP = re.compile(r"drop_in_place|drop_glue|as core::ops::drop::Drop>::drop|bounded::drop_row")
PANIC_FMT_BODY = re.compile(
    r"^core::fmt|core::panicking|^core::panic|core::fmt::|rust_begin_unwind"
    r"|unwrap_failed|expect_failed|slice_index_fail|panic_bounds_check"
    r"|slice_error_fail|len_mismatch_fail|capacity_overflow|handle_alloc_error"
)
DOORS_DECL_OWNER = re.compile(
    r"^(?:wz-capi-pico|wz-capi-port|wz-ext-pubsub)/"
    r"|(?:^|/)(?:session_tables|row_callback|row_link)\.rs$"
)
# The design's 2.3: the rows of the session's tables that hold a callback, and
# the door objects. The session structure's types (D5) and the group slot (D2)
# are not D8's and are not in this list.
D8_DROP_TYPES = re.compile(
    r"^(?:wz_session_core::session_tables::(?:SubscriberRow|PendingGetRow|TakenRow"
    r"|QueryableRow|TokenRow)"
    r"|wz_capi_coop::engine::LatchedRow"
    r"|wz_session_core::row_callback::Listener"
    r"|wz_session_core::session_tables::ListenerAsk"
    r"|wz_capi_pico::query::QueryMarshal"
    r"|wz_capi_pico::scout::KeptHello"
    r"|wz_ext_pubsub::advanced_subscriber::host::Rows"
    r"|wz_capi_pico::session_ext::PicoSessionExt"
    r"|wz_capi_pico::keyexpr::KeyText"
    r"|wz_capi_port::(?:SubscriberSink|LivelinessSink|query::QueryableSink"
    r"|query::ReplyCallback))$"
)

# (row, kind, api floor, client floor). "down_by": at least that many bytes
# under M0; "at_most": at most that value. Every row is "not above M0" at every
# step; the floors are read with --final.
ROWS: list[tuple[str, str, int | None, int | None]] = [
    ("bounds_bytes", "down_by", 2400, 450),
    ("bounds_sites_wz", "at_most", 0, 0),
    ("borrow_flag_bytes", "at_most", 0, 0),
    ("refcell_symbols", "at_most", 0, 0),
    ("cell_bytes", "not_above_m0", None, None),
    ("d8_drop_list_bytes", "at_most", 1000, 100),
    ("drop_inlined_doors_decl_bytes", "down_by", 2000, 300),
    ("slice_error_fail_rt_bytes", "at_most", 0, 0),
    ("d8_together_bytes", "down_by", 7500, 800),
]

COUNTED = (
    "bounds_bytes", "bounds_generated_bytes", "bounds_sites_wz", "bounds_sites_other",
    "cell_bytes", "borrow_flag_bytes", "refcell_symbols",
    "drop_body_bytes", "d8_drop_list_bytes", "drop_inlined_bytes",
    "drop_inlined_doors_decl_bytes", "panic_fmt_body_bytes", "panic_fmt_inlined_bytes",
    "slice_error_fail_rt_bytes", "d8_together_bytes",
)


def owner_path(line: str) -> str:
    """A source line's file, relative to the crates (or vendor/, or the cargo registry)."""
    path = line.rsplit(":", 1)[0]
    for marker, prefix in (("/crates/", ""), ("/vendor/", "vendor/")):
        i = path.rfind(marker)
        if i >= 0:
            return prefix + path[i + len(marker):]
    m = re.search(r"/registry/src/[^/]+/(.*)$", path)
    if m:
        return "cargo/" + m.group(1)
    return path


def is_generated(owner: str) -> bool:
    return "/out/" in owner or owner.startswith("out/")


def is_wz_owned(owner: str) -> bool:
    if owner in ("?", "") or owner.startswith("/") or is_generated(owner):
        return False
    return not owner.startswith("cargo/")


def drop_type(name: str) -> str:
    """The type a drop body drops, without its generic arguments."""
    t = name
    for prefix in (
        "core::ptr::drop_in_place::<",
        "core::ptr::drop_glue::<",
        "wz_session_core::bounded::drop_row::<",
    ):
        if t.startswith(prefix):
            t = t[len(prefix):]
            break
    else:
        m = re.match(r"^<(.+?) as core::ops::drop::Drop>::drop$", t)
        if m:
            t = m.group(1)
    if t.startswith("core::option::Option<"):
        t = t[len("core::option::Option<"):]
    i = t.find("<")
    if i > 0:
        t = t[:i]
    return t.rstrip(">")


def parse(lines: Iterable[str]) -> tuple[list[str], list[list]]:
    """Bodies and instructions: [body, size, innermost line, owner line, inlined fn, text]."""
    bodies: list[str] = []
    insns: list[list] = []
    body = -1
    cur = own = inl = "?"
    prev: tuple[int, list] | None = None
    for raw in lines:
        line = raw.rstrip("\n")
        if not line:
            continue
        if line[0] in " \t":
            m = INSN.match(line)
            if m is None:
                continue
            addr = int(m.group(1), 16)
            if prev is not None and 0 < addr - prev[0] < 64:
                prev[1][1] = addr - prev[0]
            rec = [body, 0, cur, own, inl, m.group(2)]
            insns.append(rec)
            prev = (addr, rec)
            continue
        m = FUNC.match(line)
        if m:
            bodies.append(m.group(1))
            body = len(bodies) - 1
            cur = own = "?"
            inl = m.group(1)
            prev = None
            continue
        m = LINE.match(line)
        if m:
            cur = f"{m.group(1)}:{m.group(2)}"
            if not m.group(1).startswith("/rustc/"):
                own = cur
            continue
        if line.endswith("():"):
            inl = line[:-3]
    return bodies, insns


def census(lines: Iterable[str]) -> dict:
    bodies, insns = parse(lines)
    if not insns or not any(r[2].startswith("/rustc/") for r in insns):
        raise ValueError(
            "no instruction with a standard-library line: the reading needs "
            "objdump -d -l of an image that keeps its line tables"
        )
    size_of: Counter = Counter()
    for r in insns:
        size_of[r[0]] += r[1]
    drop_bodies = {i for i, n in enumerate(bodies) if DROP.search(n)}
    pf_bodies = {
        i for i, n in enumerate(bodies) if i not in drop_bodies and PANIC_FMT_BODY.search(n)
    }

    c: Counter = Counter()
    by_owner = {k: Counter() for k in ("bounds", "cells", "drop_inlined")}
    for body, size, cur, own_line, inl, text in insns:
        if body in drop_bodies or body in pf_bodies:
            continue
        owner = owner_path(own_line) if own_line != "?" else "?"
        tgt = TARGET.search(text)
        if tgt and PANIC_BOUNDS.search(tgt.group(1)):
            c["bounds_sites_wz" if is_wz_owned(owner) else "bounds_sites_other"] += 1
        rt = RUST_STD.sub("", cur.rsplit(":", 1)[0]) if cur.startswith("/rustc/") else ""
        if rt == "core/src/slice/index.rs" or (
            rt.startswith("core/src/array") and "index" in inl.lower()
        ):
            if is_generated(owner):
                c["bounds_generated_bytes"] += size
            else:
                c["bounds_bytes"] += size
                by_owner["bounds"][owner] += size
        elif rt == "core/src/cell.rs":
            c["cell_bytes"] += size
            by_owner["cells"][owner] += size
            if re.search(r"borrow|Borrow", inl):
                c["borrow_flag_bytes"] += size
        elif DROP.search(inl):
            c["drop_inlined_bytes"] += size
            by_owner["drop_inlined"][owner] += size
            if DOORS_DECL_OWNER.search(owner):
                c["drop_inlined_doors_decl_bytes"] += size
        elif rt.startswith("core/src/fmt") or rt.startswith("core/src/panic"):
            c["panic_fmt_inlined_bytes"] += size

    drop_types: Counter = Counter()
    for i, name in enumerate(bodies):
        b = size_of[i]
        if "core::cell::RefCell<" in name:
            c["refcell_symbols"] += 1
        if i in drop_bodies:
            c["drop_body_bytes"] += b
            t = drop_type(name)
            drop_types[t] += b
            if D8_DROP_TYPES.match(t):
                c["d8_drop_list_bytes"] += b
        elif i in pf_bodies:
            c["panic_fmt_body_bytes"] += b
            if "slice_error_fail_rt" in name:
                c["slice_error_fail_rt_bytes"] += b
    c["d8_together_bytes"] = (
        c["bounds_bytes"]
        + c["d8_drop_list_bytes"]
        + c["drop_inlined_doors_decl_bytes"]
        + c["slice_error_fail_rt_bytes"]
    )
    out: dict = {k: c[k] for k in COUNTED}
    out["total_bytes"] = sum(size_of.values())
    out["top"] = {
        "bounds_by_owner": by_owner["bounds"].most_common(25),
        "cells_by_owner": by_owner["cells"].most_common(15),
        "drop_inlined_by_owner": by_owner["drop_inlined"].most_common(15),
        "drop_bodies_by_type": drop_types.most_common(25),
    }
    return out


def compare(m0: dict, now: dict, case: str, final: bool) -> list[tuple[str, int, int, str, bool]]:
    """One (row, M0, now, rule, pass) per row of ROWS."""
    rows = []
    for key, kind, api, client in ROWS:
        before, after = int(m0[key]), int(now[key])
        floor = api if case == "api" else client
        ok = after <= before
        rule = "not above M0"
        if final and kind == "down_by" and floor is not None:
            ok = ok and before - after >= floor
            rule = f"at least {floor} under M0"
        elif final and kind == "at_most" and floor is not None:
            ok = ok and after <= floor
            rule = f"at most {floor}"
        rows.append((key, before, after, rule, ok))
    return rows


def objdump_lines(image: str) -> list[str]:
    try:
        run = subprocess.run(
            ["objdump", "-d", "-l", "-C", "--no-show-raw-insn", image],
            check=False,
            capture_output=True,
            text=True,
        )
    except OSError as err:
        raise ValueError(f"objdump could not run: {err}") from err
    if run.returncode != 0:
        raise ValueError(f"objdump failed on {image}: {run.stderr.strip()[-300:]}")
    return run.stdout.splitlines()


def show(result: dict) -> None:
    for k, v in result.items():
        if k != "top":
            print(f"{k:32s} {v}")
    for k, rows in result["top"].items():
        print(f"# {k}")
        for name, b in rows:
            print(f"  {b:7d}  {name}")


# One body for each rule. The bytes each class takes are counted by hand in
# FIXTURE_EXPECTED, by the addresses: an instruction's size is the distance to
# the next one, and a body's last instruction counts 0.
FIXTURE = """
lib.so:     file format elf64-x86-64


Disassembly of section .text:

0000000000001000 <wz_session_core::bounded::admit>:
wz_session_core::bounded::admit():
/wz/crates/wz-session-core/src/bounded.rs:10
    1000:\tmov    %rdi,%rax
get<u8>():
/rustc/0123abcd/library/core/src/slice/index.rs:300
    1003:\tcmp    $0x4,%rsi
    1007:\tjae    1010 <wz_session_core::bounded::admit+0x10>
wz_session_core::bounded::admit():
/wz/crates/wz-session-core/src/bounded.rs:11
    1009:\tcall   3000 <core::panicking::panic_bounds_check>
    100e:\tret

0000000000001100 <wz_session_core::keyexpr_match::walk>:
/wz/crates/wz-session-core/../../out/wz-session-core/keyexpr_chunk_end.rs:27
    1100:\tmov    %rsi,%rax
get<u8>():
/rustc/0123abcd/library/core/src/slice/index.rs:300
    1103:\tcmp    %rax,%rdx
    1106:\tret

0000000000001200 <z_put>:
/wz/crates/wz-capi-pico/src/put.rs:5
    1200:\tpush   %rbx
borrow_mut<u8>():
/rustc/0123abcd/library/core/src/cell.rs:1000
    1201:\tcmpq   $0x0,(%rdi)
    1205:\tmovq   $0xffffffffffffffff,(%rdi)
get<u8>():
/rustc/0123abcd/library/core/src/cell.rs:500
    120c:\tmov    0x8(%rdi),%rax
drop_in_place<wz_capi_pico::put::Held>():
/rustc/0123abcd/library/core/src/ptr/mod.rs:523
    1210:\tcall   1400 <core::ptr::drop_in_place::<wz_session_core::session_tables::SubscriberRow<u8>>>
write_str():
/rustc/0123abcd/library/core/src/fmt/mod.rs:200
    1215:\tmov    %rax,%rdi
z_put():
/wz/crates/wz-capi-pico/src/put.rs:6
    1218:\tpop    %rbx
    1219:\tret

0000000000001400 <core::ptr::drop_in_place::<wz_session_core::session_tables::SubscriberRow<u8>>>:
/wz/crates/wz-session-core/src/session_tables.rs:40
    1400:\tpush   %rax
get<u8>():
/rustc/0123abcd/library/core/src/slice/index.rs:300
    1401:\tcmp    $0x1,%rsi
    1405:\tret

0000000000001500 <core::ptr::drop_in_place::<wz_capi_coop::engine::Session<u8>>>:
    1500:\tpush   %rax
    1501:\tpop    %rax
    1502:\tret

0000000000001600 <<wz_capi_pico::session_ext::PicoSessionExt as core::ops::drop::Drop>::drop>:
    1600:\tnop
    1601:\tret

0000000000001700 <core::str::slice_error_fail_rt>:
/rustc/0123abcd/library/core/src/str/mod.rs:80
    1700:\tsub    $0x8,%rsp
    1704:\tcall   3000 <core::panicking::panic_bounds_check>
    1709:\tret

0000000000001800 <<core::cell::RefCell<wz_runtime_posix::PosixEntropy> as wz_runtime_coop::session_runtime::DrawsEntropy>::try_draw>:
/wz/crates/wz-runtime-coop/src/session_runtime.rs:9
    1800:\tmov    %rdi,%rax
    1803:\tret

0000000000001900 <<core::str::pattern::CharSearcher as core::str::pattern::Searcher>::next_match>:
/rustc/0123abcd/library/core/src/str/pattern.rs:300
    1900:\tcall   3000 <core::panicking::panic_bounds_check>
    1905:\tret

0000000000003000 <core::panicking::panic_bounds_check>:
    3000:\tud2
    3002:\tret
"""

FIXTURE_EXPECTED = {
    # admit's get: 1003 (4) + 1007 (2); the get inside the drop body is the body's.
    "bounds_bytes": 6,
    # the generated walk's get: 1103 (3).
    "bounds_generated_bytes": 3,
    # admit's call (owner bounded.rs); the call inside slice_error_fail_rt is
    # that body's; the searcher's call has no wz owner.
    "bounds_sites_wz": 1,
    "bounds_sites_other": 1,
    # z_put: borrow_mut 1201 (4) + 1205 (7), get 120c (4).
    "cell_bytes": 15,
    "borrow_flag_bytes": 11,
    "refcell_symbols": 1,
    # SubscriberRow 5 + Session 2 + PicoSessionExt 1.
    "drop_body_bytes": 8,
    "d8_drop_list_bytes": 6,
    # z_put's inlined drop_in_place 1210 (5), owned by wz-capi-pico.
    "drop_inlined_bytes": 5,
    "drop_inlined_doors_decl_bytes": 5,
    # slice_error_fail_rt 9 + panic_bounds_check 2.
    "panic_fmt_body_bytes": 11,
    # z_put's write_str 1215 (3).
    "panic_fmt_inlined_bytes": 3,
    "slice_error_fail_rt_bytes": 9,
    # 6 + 6 + 5 + 9.
    "d8_together_bytes": 26,
    # admit 14, walk 6, z_put 25, SubscriberRow 5, Session 2, PicoSessionExt 1,
    # slice_error_fail_rt 9, try_draw 3, next_match 5, panic_bounds_check 2.
    "total_bytes": 72,
}


def selftest() -> int:
    failures: list[str] = []
    got = census(FIXTURE.splitlines())
    for key, want in FIXTURE_EXPECTED.items():
        if got[key] != want:
            failures.append(f"census {key}: {got[key]} != {want}")
    if got["top"]["bounds_by_owner"][:1] != [("wz-session-core/src/bounded.rs", 6)]:
        failures.append(f"bounds owner: {got['top']['bounds_by_owner']}")

    for name, want in (
        ("core::ptr::drop_in_place::<wz_session_core::session_tables::SubscriberRow<u8>>",
         "wz_session_core::session_tables::SubscriberRow"),
        ("core::ptr::drop_glue::<core::option::Option<wz_capi_coop::engine::LatchedRow<A, B>>>",
         "wz_capi_coop::engine::LatchedRow"),
        ("<wz_capi_pico::session_ext::PicoSessionExt as core::ops::drop::Drop>::drop",
         "wz_capi_pico::session_ext::PicoSessionExt"),
        ("wz_session_core::bounded::drop_row::<wz_capi_coop::engine::group::GroupSlot<X>>",
         "wz_capi_coop::engine::group::GroupSlot"),
    ):
        if drop_type(name) != want:
            failures.append(f"drop_type({name!r}) = {drop_type(name)!r}, not {want!r}")
    if D8_DROP_TYPES.match("wz_capi_coop::engine::group::GroupSlot"):
        failures.append("the group slot is D2's, not on D8's list")

    try:
        census(["0000000000001000 <f>:", "    1000:\tret"])
        failures.append("a reading with no line table was accepted")
    except ValueError:
        pass

    # Each step: an unchanged reading passes, a row that rises fails.
    if not all(r[4] for r in compare(got, got, "api", final=False)):
        failures.append("an unchanged reading failed the step rule")
    risen = dict(got, bounds_bytes=got["bounds_bytes"] + 1)
    if all(r[4] for r in compare(got, risen, "api", final=False)):
        failures.append("a risen bounds row passed the step rule")

    # The floors: a reading past the api's passes, one row short of them fails,
    # and the client's lower drop-list floor refuses what the api's admits.
    m0 = {k: 0 for k, *_ in ROWS}
    m0.update(bounds_bytes=3000, bounds_sites_wz=3, cell_bytes=100, d8_drop_list_bytes=4000,
              drop_inlined_doors_decl_bytes=3000, slice_error_fail_rt_bytes=283,
              d8_together_bytes=10283)
    done = dict(m0, bounds_bytes=500, bounds_sites_wz=0, d8_drop_list_bytes=900,
                drop_inlined_doors_decl_bytes=900, slice_error_fail_rt_bytes=0,
                d8_together_bytes=2300)
    if not all(r[4] for r in compare(m0, done, "api", final=True)):
        failures.append(f"a reading past the floors failed: {compare(m0, done, 'api', True)}")
    short = dict(done, d8_drop_list_bytes=1001, d8_together_bytes=2401)
    if all(r[4] for r in compare(m0, short, "api", final=True)):
        failures.append("a drop list above its api floor passed the final rule")
    if all(r[4] for r in compare(m0, done, "client", final=True)):
        failures.append("a drop list of 900 passed the client's floor of 100")
    if not all(r[4] for r in compare(m0, short, "api", final=False)):
        failures.append("a reading under M0 failed the step rule")

    for f in failures:
        print(f"rust_residue_census selftest: FAIL {f}", file=sys.stderr)
    print(f"rust_residue_census selftest: {len(failures)} failure(s)")
    return 1 if failures else 0


def main(argv: list[str]) -> int:
    ap = argparse.ArgumentParser(description=(__doc__ or "").splitlines()[0])
    src = ap.add_mutually_exclusive_group(required=True)
    src.add_argument("--image")
    src.add_argument("--disassembly")
    src.add_argument("--compare", nargs=2, metavar=("M0_JSON", "NOW_JSON"))
    src.add_argument("--selftest", action="store_true")
    ap.add_argument("--json")
    ap.add_argument("--case", choices=("api", "client"))
    ap.add_argument("--final", action="store_true")
    args = ap.parse_args(argv)

    if args.selftest:
        return selftest()
    if args.compare:
        if args.case is None:
            ap.error("--compare needs --case")
        with open(args.compare[0], encoding="utf-8") as fh:
            m0 = json.load(fh)
        with open(args.compare[1], encoding="utf-8") as fh:
            now = json.load(fh)
        rows = compare(m0, now, args.case, args.final)
        for key, before, after, rule, ok in rows:
            verdict = "PASS" if ok else "FAIL"
            print(f"{verdict}  {key:32s} M0 {before:7d}  now {after:7d}  ({rule})")
        return 0 if all(r[4] for r in rows) else 1
    try:
        if args.image:
            lines = objdump_lines(args.image)
        else:
            with open(args.disassembly, encoding="utf-8", errors="replace") as fh:
                lines = fh.read().splitlines()
        result = census(lines)
    except ValueError as err:
        print(f"rust_residue_census: {err}", file=sys.stderr)
        return 2
    show(result)
    if args.json:
        with open(args.json, "w", encoding="utf-8") as fh:
            json.dump(result, fh, indent=1)
    return 0


if __name__ == "__main__":
    import pathlib
    sys.path.insert(0, str(pathlib.Path(__file__).resolve().parent))
    import tool_memory

    tool_memory.hold(__file__)
    sys.exit(main(sys.argv[1:]))

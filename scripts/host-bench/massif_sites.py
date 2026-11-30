#!/usr/bin/env python3
# SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
# SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
"""The reader of a massif file by allocation site, the judgement half of heap_sites.py (which runs the
routers under massif on the host): massif's peak snapshot is read as a tree of call stacks and every byte of
it given to one site, the first frame under the allocator that is not allocator plumbing (the global
allocator, alloc, core, std, hashbrown). The sites are summed by crate and by module (the first two segments
of a Rust path), and a load phase is read against an idle one, module by module, so a fixed reservation and
what a flow adds are told apart.

    massif_sites.py --selftest
        the massif reader and the attribution, over synthetic output
    massif_sites.py read LOAD [IDLE] [--top 25]
        the peak snapshot of a massif file by crate, module and site; with IDLE, each module of LOAD
        past IDLE's

Exit 0 read; 2 an input refused (a file missing, no snapshot with a tree).
"""

from __future__ import annotations

import argparse
import fnmatch
import pathlib
import re
import sys

# Frames that only carry an allocation to the C allocator: a byte is given to the first frame below
# them (its caller), the code that asked.
PLUMBING = ("malloc", "calloc", "realloc", "posix_memalign", "aligned_alloc", "memalign",
            "__rust_alloc*", "__rust_realloc", "__rust_alloc_zeroed", "__rdl_*", "__rg_*",
            "alloc::*", "<alloc::*", "core::*", "<core::*", "std::*", "<std::*",
            "hashbrown::*", "<hashbrown::*")
BELOW = "(below massif's threshold)"


class Refused(Exception):
    """An input this reader does not take; exit 2."""


class Node:
    def __init__(self, size: int, function: str | None, depth: int) -> None:
        self.size, self.function, self.depth = size, function, depth
        self.children: list[Node] = []


class Snapshot:
    def __init__(self, number: int) -> None:
        self.number = number
        self.time = 0
        self.heap = 0
        self.extra = 0
        self.kind = "empty"
        self.tree: Node | None = None


TREE_LINE = re.compile(r"^( *)n(\d+): (\d+) (.*)$")


def frame_function(label: str) -> str | None:
    """The function of a tree line's label: "0x4C2DB8F: f (face.rs:12)" and one with no line
    table, "0x4C2DB8F: f (in /usr/lib/libc.so.6)", are f; a below-threshold line
    ("in 3 places, all below massif's threshold (1.00%)") has none."""
    if label.startswith("in ") and "below massif's threshold" in label:
        return None
    text = re.sub(r"^0x[0-9A-Fa-f]+: ", "", label)
    if text.endswith(")") and " (" in text:
        text = text[:text.rindex(" (")]
    return text.strip() or "???"


def parse_massif(text: str, where: str) -> list[Snapshot]:
    snaps: list[Snapshot] = []
    stack: list[Node] = []
    for number, raw in enumerate(text.splitlines(), 1):
        line = raw.rstrip("\n")
        if line.startswith("snapshot="):
            snaps.append(Snapshot(int(line.split("=", 1)[1])))
            stack = []
            continue
        if not snaps:
            continue
        snap = snaps[-1]
        tree = TREE_LINE.match(line)
        if tree:
            depth = len(tree.group(1))
            label = tree.group(4)
            node = Node(int(tree.group(3)), None if depth == 0 else frame_function(label), depth)
            if depth == 0:
                snap.tree = node
                stack = [node]
                continue
            while stack and stack[-1].depth >= depth:
                stack.pop()
            if not stack or stack[-1].depth != depth - 1:
                raise Refused(f"{where}:{number}: a tree line at depth {depth} with no parent")
            stack[-1].children.append(node)
            stack.append(node)
            continue
        key, sep, value = line.partition("=")
        if not sep:
            continue
        if key == "time":
            snap.time = int(value)
        elif key == "mem_heap_B":
            snap.heap = int(value)
        elif key == "mem_heap_extra_B":
            snap.extra = int(value)
        elif key == "heap_tree":
            snap.kind = value.strip()
    return snaps


def peak_of(snaps: list[Snapshot], where: str) -> Snapshot:
    """The snapshot massif marked as the peak; else the detailed one that held the most."""
    with_tree = [s for s in snaps if s.tree is not None]
    peaks = [s for s in with_tree if s.kind == "peak"]
    if peaks:
        return peaks[-1]
    if not with_tree:
        raise Refused(f"{where} has no snapshot with a tree")
    return max(with_tree, key=lambda s: s.heap)


def plumbing(function: str) -> bool:
    return any(fnmatch.fnmatchcase(function, p) for p in PLUMBING)


def sites(tree: Node) -> dict[str, int]:
    """Every byte of the tree given to the first frame under the allocator that is not plumbing; what
    massif left below its threshold goes to a site of its own, named by the plumbing frame above it."""
    out: dict[str, int] = {}

    def give(name: str, size: int) -> None:
        out[name] = out.get(name, 0) + size

    def walk(node: Node, under: str) -> None:
        if node.function is None:
            give(f"{BELOW} under {under}", node.size)
            return
        if plumbing(node.function) and node.children:
            for child in node.children:
                walk(child, node.function)
            rest = node.size - sum(c.size for c in node.children)
            if rest > 0:
                give(node.function, rest)
            return
        give(node.function, node.size)

    for child in tree.children:
        walk(child, "the allocator")
    rest = tree.size - sum(c.size for c in tree.children)
    if rest > 0:
        give("(not in the tree)", rest)
    return out


def module_of(function: str, segments: int = 2) -> str:
    """The crate and module a site's function lies in: the first segments of its Rust path, the type's
    path for a method of "<Type as Trait>"; a C function is its own name."""
    if function.startswith(BELOW):
        return BELOW
    text = function.lstrip("<&")
    for word in ("mut ", "dyn ", "const "):
        if text.startswith(word):
            text = text[len(word):]
    path = re.split(r"[<> (]", text, maxsplit=1)[0]
    parts = [p for p in path.split("::") if p]
    if len(parts) < 2:
        return function
    return "::".join(parts[:segments])


def summed(by_site: dict[str, int], segments: int) -> dict[str, int]:
    out: dict[str, int] = {}
    for function, size in by_site.items():
        key = module_of(function, segments)
        out[key] = out.get(key, 0) + size
    return out


def read_file(path: pathlib.Path) -> tuple[Snapshot, dict[str, int]]:
    if not path.exists():
        raise Refused(f"{path} is missing")
    peak = peak_of(parse_massif(path.read_text(encoding="utf-8", errors="replace"), str(path)), str(path))
    assert peak.tree is not None
    return peak, sites(peak.tree)


def table(title: str, figures: dict[str, int], total: int, top: int) -> list[str]:
    lines = [f"  {title}:"]
    for name, size in sorted(figures.items(), key=lambda kv: -kv[1])[:top]:
        share = 100.0 * size / total if total else 0.0
        lines.append(f"    {size:>12,} B {share:5.1f}%  {name}")
    return lines


def report(load: pathlib.Path, idle: pathlib.Path | None, top: int) -> list[str]:
    peak, by_site = read_file(load)
    lines = [f"  {load.name}: peak snapshot {peak.number}, heap {peak.heap:,} B, allocator's extra {peak.extra:,} B"]
    lines += table("by crate", summed(by_site, 1), peak.heap, top)
    lines += table("by module", summed(by_site, 2), peak.heap, top)
    lines += table("by site", by_site, peak.heap, top)
    if idle is not None:
        base, base_sites = read_file(idle)
        lines.append(f"  {idle.name}: peak snapshot {base.number}, heap {base.heap:,} B")
        now, then = summed(by_site, 2), summed(base_sites, 2)
        grown = {k: now.get(k, 0) - then.get(k, 0) for k in set(now) | set(then)}
        lines += table(f"by module, {load.name} past {idle.name}", grown, peak.heap - base.heap, top)
    return lines


# -- the selftest -----------------------------------------------------------------------------------

SELFTEST_MASSIF = """desc: --peak-inaccuracy=0
cmd: router --config doc.json5
time_unit: i
#-----------
snapshot=0
#-----------
time=0
mem_heap_B=0
mem_heap_extra_B=0
mem_stacks_B=0
heap_tree=empty
#-----------
snapshot=1
#-----------
time=100
mem_heap_B=1000
mem_heap_extra_B=40
mem_stacks_B=0
heap_tree=peak
n3: 1000 (heap allocation functions) malloc/new/new[], --alloc-fns, etc.
 n2: 700 0x1000: __rdl_alloc (in /usr/local/bin/router)
  n2: 600 0x1100: <alloc::raw_vec::RawVec<T,A>>::grow_one (in /usr/local/bin/router)
   n0: 400 0x1200: wz_session_core::session_tables::SessionTables::add (session_tables.rs:30)
   n0: 200 0x1300: <wz_runtime_tokio::face::Face as core::clone::Clone>::clone (face.rs:40)
  n0: 100 in 2 places, all below massif's threshold (0.10%)
 n0: 200 0x2000: tokio::runtime::task::raw::RawTask::new (in /usr/local/bin/router)
 n0: 100 0x3000: alloc::alloc::exchange_malloc (in /usr/local/bin/router)
#-----------
snapshot=2
#-----------
time=200
mem_heap_B=800
mem_heap_extra_B=30
mem_stacks_B=0
heap_tree=detailed
n1: 800 (heap allocation functions) malloc/new/new[], --alloc-fns, etc.
 n0: 800 0x1200: wz_session_core::session_tables::SessionTables::add (session_tables.rs:30)
"""


def cmd_selftest() -> int:
    ok = bad = 0

    def expect(name: str, got: object, want: object) -> None:
        nonlocal ok, bad
        if got == want:
            ok += 1
        else:
            bad += 1
            print(f"  massif-sites selftest FAIL: {name}: {got!r}, not {want!r}", file=sys.stderr)

    def refused(name: str, call) -> None:
        nonlocal ok, bad
        try:
            call()
        except Refused:
            ok += 1
            return
        bad += 1
        print(f"  massif-sites selftest FAIL: {name}: not refused", file=sys.stderr)

    snaps = parse_massif(SELFTEST_MASSIF, "selftest")
    expect("three snapshots", len(snaps), 3)
    peak = peak_of(snaps, "selftest")
    expect("the peak is the one massif marked, not the last detailed", peak.number, 1)
    expect("the peak's heap and the allocator's extra", (peak.heap, peak.extra), (1000, 40))
    assert peak.tree is not None
    expect("the root's children", len(peak.tree.children), 3)
    by_site = sites(peak.tree)
    expect("a byte goes past the global allocator and RawVec to the code that asked",
           by_site.get("wz_session_core::session_tables::SessionTables::add"), 400)
    expect("a method of <Type as Trait> is a site", by_site.get("<wz_runtime_tokio::face::Face as core::clone::Clone>::clone"), 200)
    expect("a third-party crate is a site", by_site.get("tokio::runtime::task::raw::RawTask::new"), 200)
    expect("a plumbing leaf with no caller in the tree keeps its bytes", by_site.get("alloc::alloc::exchange_malloc"), 100)
    expect("below the threshold, named by the plumbing above it",
           by_site.get(f"{BELOW} under __rdl_alloc"), 100)
    expect("every byte of the peak is given to a site", sum(by_site.values()), 1000)
    expect("module of a path", module_of("wz_session_core::session_tables::SessionTables::add"),
           "wz_session_core::session_tables")
    expect("module of <Type as Trait>", module_of("<wz_runtime_tokio::face::Face as core::clone::Clone>::clone"),
           "wz_runtime_tokio::face")
    expect("crate of a path", module_of("tokio::runtime::task::raw::RawTask::new", 1), "tokio")
    expect("a C function is its own module", module_of("_z_malloc"), "_z_malloc")
    expect("by crate", summed(by_site, 1).get("wz_session_core"), 400)
    expect("frame of a label", frame_function("0x1200: f::g (face.rs:3)"), "f::g")
    expect("frame of a label with no line table", frame_function("0x1000: f (in /usr/local/bin/router)"), "f")
    expect("frame of a label with no file", frame_function("0x1200: ???"), "???")
    expect("a below-threshold label has no frame", frame_function("in 1 place, below massif's threshold (0.10%)"), None)
    refused("a tree line with no parent", lambda: parse_massif(
        "snapshot=0\nheap_tree=peak\nn1: 10 (heap allocation functions) x\n   n0: 10 0x1: f (face.rs:1)\n", "s"))
    refused("no snapshot with a tree", lambda: peak_of(parse_massif("snapshot=0\nheap_tree=empty\n", "s"), "s"))
    print(f"  massif-sites selftest: {ok}/{ok + bad} pass")
    return 0 if bad == 0 else 1


def main(argv: list[str]) -> int:
    if argv[1:] == ["--selftest"]:
        return cmd_selftest()
    if len(argv) < 2 or argv[1] != "read":
        print(__doc__, file=sys.stderr)
        return 2
    parser = argparse.ArgumentParser(prog="massif_sites.py read")
    parser.add_argument("--top", type=int, default=25)
    parser.add_argument("load")
    parser.add_argument("idle", nargs="?")
    args = parser.parse_args(argv[2:])
    try:
        for line in report(pathlib.Path(args.load), pathlib.Path(args.idle) if args.idle else None, args.top):
            print(line)
        return 0
    except (Refused, OSError, ValueError) as err:
        print(f"massif_sites: REFUSED, {err}", file=sys.stderr)
        return 2


if __name__ == "__main__":
    sys.exit(main(sys.argv))

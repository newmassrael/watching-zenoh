#!/usr/bin/env python3
# SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
# SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
"""R<landing> (no register item) -- the code of a built C library by the crate it came from, to
find the commits between two revisions that grew the library of one profile.

    package_row_text.py measure ELF [--json OUT]
    package_row_text.py compare BEFORE.json AFTER.json
    package_row_text.py plan BASE TIP COUNT
    package_row_text.py --selftest

`measure` reads the defined function symbols of ELF (`nm`, demangled) and sums their sizes by
crate: a Rust symbol by the first crate its path names, an exported C function of the ABI by the
ABI crate, the C the library links (Mbed TLS and the TLS channel's C side) as one, the compiler's
helpers apart. The ELF is one that
keeps its symbol table: the debug file `wz_package.py` writes beside the library it built
(`libwz_capi_pico.so.debug`), the packaged library having none. It prints the table and, with
`--json`, writes it for `compare`, which prints what moved by crate.

`plan` names COUNT commits of the first-parent chain from BASE (excluded) to TIP, evenly spaced and
TIP last, and the commits of the chain that moved `rust-toolchain.toml`: the code a toolchain emits
moves with it, so a bisection holds one toolchain for every commit it builds, and measures a
toolchain move by itself, at one commit with each.

One commit's library is built in a worktree at that commit, its submodules at its pointers, the
toolchain held by the channel written into that worktree's `rust-toolchain.toml`:

    python3 scripts/lib/wz_package.py --platform linux-x86_64-glibc --artifact capi-pico \\
        --profile host-peer-ext-admin --out DIR

That is the library of the profile a host program links for wz's doors and zenoh-pico's admin
space, in the package form of the platform. Its text is the measure here, not a verdict: the
verdict of a landing is scripts/size-verdict.sh, by sections.
"""
from __future__ import annotations

import json
import re
import subprocess
import sys
from collections import Counter

#: The ABI's exported C functions, Rust functions without a crate in their name.
ABI_EXPORT = re.compile(r"^_?(z|zp|zc|zext|zenoh)_")
#: The compiler's own helpers and the memory functions it calls.
BUILTINS = re.compile(r"^(__|mem(cpy|move|set|cmp)$|bcmp$|str(len|cmp|ncmp)$)")
PATH_HEAD = re.compile(r"^[<&*\[(]*(?:dyn |mut |const )*([A-Za-z_][A-Za-z0-9_]*)::")


def crate_of(name: str) -> str:
    """The crate a demangled function symbol is attributed to."""
    head = PATH_HEAD.match(name)
    if head is not None:
        return head.group(1)
    if " as " in name:
        trait = PATH_HEAD.match(name.split(" as ", 1)[1])
        if trait is not None:
            return trait.group(1)
    if name.startswith("<"):
        # An inherent function of a primitive type (`<char>::escape_debug_ext`): the core library's.
        return "core"
    if ABI_EXPORT.match(name):
        return "abi-exports"
    if BUILTINS.match(name):
        return "compiler-builtins"
    # No crate path and no export of the ABI: a function of the C the library links (Mbed TLS,
    # the TLS channel's C side), static ones included.
    return "c"


def by_crate(nm_lines: list[str]) -> dict[str, int]:
    """The sizes of the function symbols of `nm -S -C --defined-only` lines, summed by crate, each
    address counted once (an alias names the bytes of the first symbol at its address)."""
    sizes: Counter[str] = Counter()
    seen: set[int] = set()
    for line in nm_lines:
        parts = line.split(" ", 3)
        if len(parts) != 4 or parts[2] not in ("t", "T", "w", "W"):
            continue
        address = int(parts[0], 16)
        if address in seen:
            continue
        seen.add(address)
        sizes[crate_of(parts[3])] += int(parts[1], 16)
    return dict(sizes)


def measure(elf: str) -> dict[str, int]:
    out = subprocess.run(["nm", "-S", "-C", "--defined-only", elf],
                         capture_output=True, text=True, check=True).stdout
    return by_crate(out.splitlines())


def moved(before: dict[str, int], after: dict[str, int]) -> list[tuple[str, int, int, int]]:
    """(crate, before, after, after - before) for each crate either names, the largest move
    first, the ones that did not move left out."""
    rows = [(c, before.get(c, 0), after.get(c, 0), after.get(c, 0) - before.get(c, 0))
            for c in set(before) | set(after)]
    return sorted((r for r in rows if r[3] != 0), key=lambda r: (-abs(r[3]), r[0]))


def evenly(chain: list[str], count: int) -> list[str]:
    """`count` commits of `chain` (oldest first), evenly spaced, its last one always among them."""
    if count <= 0 or not chain:
        return []
    if count >= len(chain):
        return list(chain)
    step = len(chain) / count
    return [chain[min(len(chain) - 1, int(round(step * (i + 1))) - 1)] for i in range(count)]


def git_lines(*args: str) -> list[str]:
    out = subprocess.run(["git", *args], capture_output=True, text=True, check=True).stdout
    return [line for line in out.splitlines() if line]


def print_table(sizes: dict[str, int]) -> None:
    for crate, size in sorted(sizes.items(), key=lambda kv: (-kv[1], kv[0])):
        print(f"{size:>10,}  {crate}")
    print(f"{sum(sizes.values()):>10,}  (all named functions)")


def selftest() -> int:
    ok = 0
    bad = 0

    def expect(name: str, cond: bool) -> None:
        nonlocal ok, bad
        if cond:
            ok += 1
        else:
            bad += 1
            print(f"  package-row-text selftest FAIL: {name}", file=sys.stderr)

    expect("a path is the crate it starts with",
           crate_of("wz_session_core::send::Lane::push") == "wz_session_core")
    expect("an impl is its type's crate",
           crate_of("<wz_capi_coop::engine::Engine<L> as core::ops::Drop>::drop") == "wz_capi_coop")
    expect("an impl for a type of no crate is its trait's",
           crate_of("<[u8] as core::fmt::Debug>::fmt") == "core")
    expect("a reference to a type is that type's crate",
           crate_of("<&wz_codecs::Key as core::fmt::Display>::fmt") == "wz_codecs")
    expect("an exported C function of the ABI is the exports'",
           crate_of("z_open") == "abi-exports" and crate_of("zext_capability_present") == "abi-exports"
           and crate_of("_z_bytes_len") == "abi-exports")
    expect("the C the library links is one part, static functions included, the helpers apart",
           crate_of("mbedtls_ssl_read") == "c" and crate_of("ecp_mul_comb.isra.0") == "c"
           and crate_of("__udivti3") == "compiler-builtins" and crate_of("memcpy") == "compiler-builtins")
    expect("an inherent function of a primitive type is the core library's",
           crate_of("<char>::escape_debug_ext") == "core")
    lines = ["0000000000001000 0000000000000010 T wz_a::f",
             "0000000000001000 0000000000000010 T wz_a::alias_of_f",
             "0000000000001010 0000000000000020 t <wz_b::X as core::ops::Drop>::drop",
             "0000000000002000 0000000000000008 D wz_a::DATA",
             "0000000000001030 0000000000000004 W z_open"]
    expect("functions are summed by crate, an address once, data left out",
           by_crate(lines) == {"wz_a": 16, "wz_b": 32, "abi-exports": 4})
    expect("a move is listed by crate, the largest first, the unmoved left out",
           moved({"a": 10, "b": 5, "c": 7}, {"a": 4, "b": 5, "d": 9})
           == [("d", 0, 9, 9), ("c", 7, 0, -7), ("a", 10, 4, -6)])
    chain = [f"c{i}" for i in range(1, 11)]
    expect("a plan spaces its commits evenly and ends at the tip",
           evenly(chain, 3) == ["c3", "c7", "c10"] and evenly(chain, 1) == ["c10"]
           and evenly(chain, 20) == chain and evenly(chain, 0) == [] and evenly([], 3) == [])
    print(f"  package-row-text selftest: {ok}/{ok + bad} arm(s) pass")
    return 0 if bad == 0 else 1


def main(argv: list[str]) -> int:
    if argv == ["--selftest"]:
        return selftest()
    if len(argv) in (2, 4) and argv[0] == "measure" and (len(argv) == 2 or argv[2] == "--json"):
        sizes = measure(argv[1])
        print_table(sizes)
        if len(argv) == 4:
            with open(argv[3], "w", encoding="utf-8") as out:
                json.dump(sizes, out, indent=1, sort_keys=True)
        return 0
    if len(argv) == 3 and argv[0] == "compare":
        with open(argv[1], encoding="utf-8") as a, open(argv[2], encoding="utf-8") as b:
            before, after = json.load(a), json.load(b)
        for crate, was, now, delta in moved(before, after):
            print(f"{delta:>+10,}  {was:>10,} -> {now:>10,}  {crate}")
        total = sum(after.values()) - sum(before.values())
        print(f"{total:>+10,}  {sum(before.values()):>10,} -> {sum(after.values()):>10,}  (all)")
        return 0
    if len(argv) == 4 and argv[0] == "plan" and argv[3].isdigit():
        base, tip = argv[1], argv[2]
        chain = git_lines("rev-list", "--first-parent", "--reverse", f"{base}..{tip}")
        for sha in evenly(chain, int(argv[3])):
            print(f"measure {sha}")
        for sha in git_lines("log", "--first-parent", "--format=%H", f"{base}..{tip}",
                             "--", "rust-toolchain.toml"):
            print(f"toolchain {sha}")
        print(f"chain {len(chain)} commit(s)")
        return 0
    print(__doc__, file=sys.stderr)
    return 2


if __name__ == "__main__":
    import pathlib

    sys.path.insert(0, str(pathlib.Path(__file__).resolve().parent))
    import tool_memory

    tool_memory.hold(__file__)
    sys.exit(main(sys.argv[1:]))

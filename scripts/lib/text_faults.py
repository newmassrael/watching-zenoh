#!/usr/bin/env python3
# SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
# SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

"""R<landing> (no register item) -- the functions whose run in a native process faulted a page of a C library's
code in, read off the process's page faults (docs/size/win-budget/rss.md section 5.4).

    text_faults.py report LIBRARY PROFILE...
    text_faults.py add LIBRARY SCRIPT PROFILE...
    text_faults.py --selftest

A run-text list lays out together the functions a traced run executed (`run_text.make`), and that trace runs
each probe under callgrind, many times slower than the host runs it: a path a process takes only at its own pace
(a wait that ends at its bound, a send that meets a full stream, a peer that has already gone) is never traced,
and its first run in a measured process faults its page of the cold text in, with the window the kernel maps
around a fault. A PROFILE is what `perf record -e page-faults:u -c 1 -d` wrote of one probe of a run made with
`perf_matrix.py run --fault-trace` (`fault_command`): every page fault of the process with its address, read
back by `perf script` (`FAULT_SCRIPT`), which names the symbol and the object the address lies in. A fault
whose address lies in a function of LIBRARY's code names that function: a run of it that found its page absent.

`report` says, for each role (`run_text.trace_group`), how many of the functions that faulted in LIBRARY's code
lie in the code its list laid out (`run_text.LOAD_TEXT_SECTION`, `run_text.RUN_TEXT_SECTION`), and names the
ones outside it, largest first. `add` appends the lines of the functions outside it to the list SCRIPT, after
its own, so the next link lays them out with the run; a function the window of an earlier fault had already
mapped faults nothing, so the next run's report names what this one's hid, until none lies outside. Each exits
0 when no function outside the run faulted (`add` also once it wrote the list), 1 when one did, 2 when an
input was refused, 3 when no profile names a fault in LIBRARY's code.
"""

from __future__ import annotations

import pathlib
import re
import struct
import subprocess
import sys
from dataclasses import dataclass, field

sys.path.insert(0, str(pathlib.Path(__file__).resolve().parent))
import elf_facts  # noqa: E402  (a library's sections)
import run_text  # noqa: E402  (the list a library's code is laid out by)

#: What a run with --fault-trace starts each probe under: every page fault of the process in user space, one
#: sample each, with its address. A fault is taken at a page's first touch, so the count is small whatever the run's
#: length, and the probe runs at its own pace.
FAULT_TRACE_TOOL = ("perf", "record", "-q", "-e", "page-faults:u", "-c", "1", "-d")
#: How a profile is read back: the address of each fault, with the symbol and the object perf finds it in, the
#: names left as the library's symbol table holds them.
FAULT_SCRIPT = ("perf", "script", "-F", "addr,sym,dso", "--no-demangle", "-i")
#: The suffix of a profile's file: the cell's tag, the role and a count make the rest (`run_text.TRACE_NAME`).
PROFILE_SUFFIX = ".faults"
#: One fault as `FAULT_SCRIPT` prints it: the address, the symbol (with an offset when perf adds one) and the
#: object in parentheses.
FAULT_LINE = re.compile(r"\s*(?P<addr>[0-9a-fA-F]+)\s+(?P<sym>\S+)\s+\((?P<dso>[^()]*)\)\s*")
#: The symbol perf prints for an address it finds in no symbol.
UNNAMED = "[unknown]"


def fault_command(program: list[str], out: pathlib.Path) -> list[str]:
    """`program` started under `FAULT_TRACE_TOOL`, its profile written to `out`."""
    return [*FAULT_TRACE_TOOL, "-o", str(out), "--", *program]


def fault_names(text: str, library: str) -> dict[str, int]:
    """The faults `FAULT_SCRIPT`'s output `text` places in the object whose file name is `library`, counted by the
    symbol perf named (UNNAMED for an address in none); a line of another shape, or of another object, is not
    counted."""
    out: dict[str, int] = {}
    for line in text.splitlines():
        found = FAULT_LINE.fullmatch(line)
        if found is None or pathlib.PurePath(found["dso"].strip()).name != library:
            continue
        name = found["sym"].split("+0x", 1)[0]
        out[name] = out.get(name, 0) + 1
    return out


def profile_group(path: pathlib.Path) -> str:
    """The role a profile is counted in (`run_text.trace_group` of its name without PROFILE_SUFFIX)."""
    return run_text.trace_group(pathlib.Path(path.name.removesuffix(PROFILE_SUFFIX)))


def laid_spans(sections: list[elf_facts.Section]) -> list[tuple[int, int]]:
    """The address spans, start and end, of the code a run-text list laid out (`run_text.LOAD_TEXT_SECTION` and
    `run_text.RUN_TEXT_SECTION`) among `sections`; none for a library linked without a list."""
    names = (run_text.LOAD_TEXT_SECTION, run_text.RUN_TEXT_SECTION)
    return [(s.addr, s.addr + s.size) for s in sections if s.name in names and s.size > 0]


@dataclass
class Placed:
    """What faulted in one role's code: the functions inside the laid-out run and outside it, by name, each with
    its faults; the faults perf named no symbol of (`unnamed`), and those in a symbol that is no function of the
    library's text (`data`: its data, read-only or written)."""

    inside: dict[str, int] = field(default_factory=dict)
    outside: dict[str, int] = field(default_factory=dict)
    unnamed: int = 0
    data: int = 0


def place(faults: dict[str, int], symbols: list[tuple[int, int, str]], spans: list[tuple[int, int]]) -> Placed:
    """Each fault of `faults` (`fault_names`) placed by the function it names among `symbols` (address, size, name:
    `run_text.text_symbols`): inside a span of `spans` (`laid_spans`) when the function starts in one."""
    where = {name: address for address, _, name in symbols}
    out = Placed()
    for name, count in faults.items():
        if name == UNNAMED:
            out.unnamed += count
        elif name not in where:
            out.data += count
        elif any(start <= where[name] < end for start, end in spans):
            out.inside[name] = out.inside.get(name, 0) + count
        else:
            out.outside[name] = out.outside.get(name, 0) + count
    return out


def outside_lines(outside: set[str], lines: list[str],
                  merged: dict[str, list[str]] | None = None) -> tuple[list[str], int]:
    """The list's `lines` with the lines of the functions `outside` after them, by name, each line once, a function
    the compiler merged with others (`merged`, `run_text.merged_names`) by the lines of each of them; and how many
    of those functions no line can place (`run_text.section_patterns` takes no such name)."""
    added = list(lines)
    unplaceable = 0
    for name in sorted(outside):
        patterns = run_text.placed_lines(name, merged or {})
        if not patterns:
            unplaceable += 1
        added += [pattern for pattern in patterns if pattern not in added]
    return added, unplaceable


def read_profile(path: pathlib.Path) -> str:
    """A profile read back by `FAULT_SCRIPT`."""
    return subprocess.run([*FAULT_SCRIPT, str(path)], capture_output=True, text=True, check=True).stdout


def placed_roles(library: pathlib.Path,
                 profiles: list[pathlib.Path]) -> tuple[dict[str, Placed], list[tuple[int, int, str]]]:
    """Each role's `Placed` of the faults `profiles` place in `library`'s code, and its text symbols
    (`run_text.text_symbols`); an input that does not read is refused (`run_text.Refused`)."""
    try:
        data = library.read_bytes()
        spans = laid_spans(elf_facts.sections(data))
        listing = subprocess.run(["nm", "--defined-only", "-S", str(library)], capture_output=True, text=True,
                                 check=True).stdout
        texts = [(profile_group(path), read_profile(path)) for path in profiles]
    except (OSError, struct.error, elf_facts.ElfError, subprocess.CalledProcessError) as why:
        raise run_text.Refused(str(why)) from None
    symbols = run_text.text_symbols(listing)
    roles: dict[str, dict[str, int]] = {}
    for group, text in texts:
        into = roles.setdefault(group, {})
        for name, count in fault_names(text, library.name).items():
            into[name] = into.get(name, 0) + count
    return {group: place(faults, symbols, spans) for group, faults in sorted(roles.items())}, symbols


def symbol_sizes(symbols: list[tuple[int, int, str]]) -> dict[str, int]:
    """The size of each text symbol of `symbols` (`run_text.text_symbols`) by name."""
    return {name: size for _, size, name in symbols}


def said(placed: dict[str, Placed], sizes: dict[str, int], library: str) -> int:
    """Print each role's faults in `library`'s code and the functions outside the run, largest first; the exit of
    `report`."""
    if not any(p.inside or p.outside or p.unnamed for p in placed.values()):
        print(f"text-faults NOT-MEASURED, no profile names a fault in {library}'s code (a run with --fault-trace "
              "writes them)", flush=True)
        return 3
    for group, p in placed.items():
        print(f"text-faults {group}: {len(p.inside) + len(p.outside)} function(s) of {library} faulted, "
              f"{len(p.outside)} outside the laid-out run; {p.unnamed} fault(s) in no symbol, {p.data} in its data",
              flush=True)
    outside = {name for p in placed.values() for name in p.outside}
    for name in sorted(outside, key=lambda n: (-sizes.get(n, 0), n)):
        roles = ", ".join(group for group, p in placed.items() if name in p.outside)
        print(f"text-faults outside: {sizes.get(name, 0)} byte(s) {name} ({roles})", flush=True)
    return 1 if outside else 0


def report(library: pathlib.Path, profiles: list[pathlib.Path]) -> int:
    try:
        placed, symbols = placed_roles(library, profiles)
    except run_text.Refused as why:
        print(f"text-faults refused: {why}", file=sys.stderr, flush=True)
        return 2
    return said(placed, symbol_sizes(symbols), library.name)


def add(library: pathlib.Path, script: pathlib.Path, profiles: list[pathlib.Path]) -> int:
    try:
        placed, symbols = placed_roles(library, profiles)
        head, lines = run_text.run_text_parts(script.read_text(encoding="utf-8"))
    except (OSError, run_text.Refused) as why:
        print(f"text-faults refused: {why}", file=sys.stderr, flush=True)
        return 2
    verdict = said(placed, symbol_sizes(symbols), library.name)
    if verdict != 1:
        return verdict
    added, unplaceable = outside_lines({n for p in placed.values() for n in p.outside}, lines,
                                       run_text.merged_names(symbols))
    try:
        script.write_text(head + run_text.run_text_body(added), encoding="utf-8")
    except OSError as why:
        print(f"text-faults refused: {why}", file=sys.stderr, flush=True)
        return 2
    print(f"text-faults wrote {script}: {len(added) - len(lines)} line(s) added after its {len(lines)}; "
          f"{unplaceable} function(s) no line places", flush=True)
    return 0


def selftest() -> int:
    passed = failed = 0

    def expect(name: str, condition: bool) -> None:
        nonlocal passed, failed
        passed, failed = passed + bool(condition), failed + (not condition)
        if not condition:
            print(f"  text-faults selftest FAIL: {name}", file=sys.stderr)

    script_out = ("    7f0000012345 _RNvNtCs1_4wz_a4open (/r/lib-W/libwz_capi_pico.so)\n"
                  "    7f0000013000 _RNvNtCs1_4wz_a4open+0x40 (/r/lib-W/libwz_capi_pico.so)\n"
                  "    7f0000020000 z_scout (/r/lib-W/libwz_capi_pico.so)\n"
                  "    7f0000030000 [unknown] (/r/lib-W/libwz_capi_pico.so)\n"
                  "    7f0000040000 malloc (/usr/lib/libc.so.6)\n"
                  "    55aa00001000 [unknown] ([heap])\n"
                  "a line perf prints of no fault\n")
    names = fault_names(script_out, "libwz_capi_pico.so")
    expect("a profile names each fault in one object by its symbol, an offset perf adds left off",
           names == {"_RNvNtCs1_4wz_a4open": 2, "z_scout": 1, UNNAMED: 1}
           and fault_names(script_out, "libc.so.6") == {"malloc": 1}
           and fault_names(script_out, "libzenohpico.so") == {} and fault_names("", "x") == {})
    expect("a profile's role is its cell's transport and role, the count and the suffix left off",
           profile_group(pathlib.Path("/d/r1-W-tcp-n-rtt-64.ping.3.faults")) == "tcp ping"
           and profile_group(pathlib.Path("r2-W-multicast-b-thr-8-paced100.sub.12.faults")) == "multicast sub")
    sections = [elf_facts.Section(".text.load", 1, 0x1000, 0x40, 0, 6, 0x1000),
                elf_facts.Section(".text.run", 1, 0x1040, 0x1000, 0, 6, 0x1040),
                elf_facts.Section(".text", 1, 0x2040, 0x3000, 0, 6, 0x2040),
                elf_facts.Section(".rodata", 1, 0x6000, 0x100, 0, 2, 0x6000)]
    spans = laid_spans(sections)
    expect("the laid-out run is the load section and the run's section, an empty one left out",
           spans == [(0x1000, 0x1040), (0x1040, 0x2040)]
           and laid_spans([elf_facts.Section(".text.run", 1, 0, 0, 0, 6, 0x1040)]) == []
           and laid_spans(sections[2:]) == [])
    symbols = [(0x1000, 0x20, "frame_dummy"), (0x1100, 0x80, "_RNvNtCs1_4wz_a4open"), (0x2040, 0x300, "z_scout"),
               (0x2400, 0x10, "z_close")]
    p = place({**names, "frame_dummy": 1, "a_static": 2}, symbols, spans)
    expect("a fault is inside when its function starts in the run, outside when it lies in the rest of the text, "
           "and a name that is no function is the library's data",
           p.inside == {"_RNvNtCs1_4wz_a4open": 2, "frame_dummy": 1} and p.outside == {"z_scout": 1}
           and p.unnamed == 1 and p.data == 2)
    expect("a library linked without a list has every function that faulted outside its run",
           set(place(names, symbols, []).outside) == {"_RNvNtCs1_4wz_a4open", "z_scout"})
    listed = [run_text.section_patterns("z_open")]
    added, unplaceable = outside_lines({"z_scout", "z_open", "a name ld takes not!"}, listed)
    expect("the functions outside the run are added after the list's own lines, each once, by name; a name no "
           "pattern takes is counted, not added",
           added == [run_text.section_patterns("z_open"), run_text.section_patterns("z_scout")]
           and unplaceable == 1 and outside_lines(set(), listed) == (listed, 0))
    merged = run_text.merged_names([(0x100, 4, "z_bytes_loan"), (0x100, 4, "z_closure_sample_loan"),
                                    (0x200, 8, "z_scout")])
    expect("a function outside the run that the compiler merged with others adds the line of each of them, since "
           "its code lies in the section of one of them",
           outside_lines({"z_closure_sample_loan", "z_scout"}, listed, merged)
           == ([*listed, run_text.section_patterns("z_bytes_loan"), run_text.section_patterns("z_closure_sample_loan"),
                run_text.section_patterns("z_scout")], 0)
           and outside_lines({"z_closure_sample_loan"}, listed)
           == ([*listed, run_text.section_patterns("z_closure_sample_loan")], 0)
           and symbol_sizes([(0x100, 4, "z_bytes_loan"), (0x200, 8, "z_scout")]) == {"z_bytes_loan": 4, "z_scout": 8})
    script = run_text.NEW_HEAD + run_text.run_text_body(listed)
    head, lines = run_text.run_text_parts(script)
    expect("a list written with the added lines reads back as run-text writes it",
           run_text.run_text_parts(head + run_text.run_text_body(added)) == (head, added) and lines == listed)
    expect("a profile is read back by perf script with the fields the reader takes",
           fault_command(["probe", "ping"], pathlib.Path("/d/x.faults"))
           == [*FAULT_TRACE_TOOL, "-o", "/d/x.faults", "--", "probe", "ping"]
           and FAULT_SCRIPT[FAULT_SCRIPT.index("-F") + 1] == "addr,sym,dso")
    print(f"  text-faults selftest: {passed}/{passed + failed} arm(s) pass")
    return 1 if failed else 0


def main(argv: list[str]) -> int:
    words = argv[1:]
    if words == ["--selftest"]:
        return selftest()
    if len(words) >= 3 and words[0] == "report":
        return report(pathlib.Path(words[1]), [pathlib.Path(w) for w in words[2:]])
    if len(words) >= 4 and words[0] == "add":
        return add(pathlib.Path(words[1]), pathlib.Path(words[2]), [pathlib.Path(w) for w in words[3:]])
    print(__doc__, file=sys.stderr)
    return 64


if __name__ == "__main__":
    import tool_memory

    tool_memory.hold(__file__)
    sys.exit(main(sys.argv))

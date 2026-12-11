#!/usr/bin/env python3
# SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
# SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
"""Where the instructions of one MCU speed cell go, function by function (docs/mcu-speed-matrix.md).

The matrix's line for a cell is the busy instructions of a window over what the window did (a sample
received, a put, a round trip). It does not say which code ran them. QEMU says it when a cell is run
with its translation log (`mcu_speed.py run --trace`): every translated block is logged once as it is
made (`-d in_asm`: an IN line, the block's first address and OBJD-T lines of its code), and every run of
a block is logged as it starts (`-d exec,nochain`: a Trace line naming the block's host pointer and its
guest address; with chaining off, no block runs unlogged). A block runs whole: under -icount QEMU makes
a block no longer than the instructions left to the budget, and an interrupt is taken between blocks.
So the instructions of a window are the sum, over the Trace lines in it, of the instructions of each
line's block, and each is given to the function whose symbol holds the block's first address. A block
that runs past its function's end (a fall-through into the next symbol) is counted in the first one.

THE BLOCK'S INSTRUCTIONS. The images are Thumb-2: a halfword whose top five bits are 0b11101, 0b11110
or 0b11111 starts a 32-bit instruction, any other one is a 16-bit instruction. A block is known by its
host pointer; the IN lines of a block are logged just before its first Trace line, so the pointer of
the first Trace line after an IN takes that IN's count, and a pointer QEMU reuses after a flush takes
the count of the block it now holds.

THE WINDOW. The program reads the kernel's busy cycles at the start and at the end of its measured span
(`busy_cycles()` in deploy/zephyr-mcu-speed/src/main.c, through `k_thread_runtime_stats_all_get`), and
nowhere else in a cell. The window is the instructions from the first entry of that function to the
second (--window names another). Its total is the busy instructions the console's RESULT line reads
plus what the idle thread ran, which is its loop around the wait.

THE OWNERS. A function belongs to the source tree its symbol's debug line names (zenoh-pico, the
kernel, the network stack, the drivers, the C library, wz's C glue, the program), or, for a Rust symbol
with no line, to the crate its demangled path starts with: wz's crates by name, core and alloc as
`rust-core`, every other crate as `rust-deps`.

    mcu_profile.py --selftest
        the block reader, the window, the owners and the per-operation figures over synthetic inputs
    mcu_profile.py read --trace FILE --nm FILE --console FILE --workload put|sub|rtt [--window FN]
                        [--top N] [--tsv FILE]
        the log of one traced cell (<stem>.qemu-trace), the nm listing of its image
        (`nm -n -S -C -l --defined-only <image>`) and its console: prints the window's instructions by
        owner and its --top (30) functions, each per operation (the RESULT line's sent, received or
        attempted round trips), with the console's busy instructions beside the total; --tsv writes
        the rows.
    mcu_profile.py allocs --log FILE --image ELF --nm FILE [--tsv FILE]
        the log of one cell run with §mcu_speed.py run --trace alloc§ (<stem>.qemu-trace: the registers
        at the entry of each of the kernel heap's doors and of the program's steps), its image and its
        nm listing: each allocation by the program's step it was made in (before the config, in
        §z_config_default§, §z_open§, a §z_declare_*§, the window), the place its first door was called
        from and the doors it went through, with the bytes asked; and how many blocks were freed.
    mcu_profile.py compare --w FILE --p FILE [--top N]
        two TSV files of `read` (arm W's and arm P's of one cell): each owner per operation in both
        arms and W less P, largest difference first, and arm W's --top (30) functions.

THE ALLOCATIONS. With §-d cpu,exec,nochain -dfilter§ over the first halfword of each door, QEMU writes the
registers at each entry of one: a kernel door's arguments are its size (or the block it frees), and the
return address of the first door an allocation entered is where the program asked for it. A door
entered from inside a shallower one, or tail-called from it (the same return address), is part of
the same allocation. The log holds no door's return, so a block is not matched to its free: the
bytes asked are what was asked, and the console's heap peak is what was held at once.

Exit 0 read; 2 an input refused (a file missing or malformed, a Trace line whose block was never
logged, a window that was not entered twice, a console with no RESULT line of the workload, an image
with none of the heap's doors, a door's entry logged without its registers).
"""

from __future__ import annotations

import argparse
import bisect
import pathlib
import re
import struct
import sys
import tempfile

HERE = pathlib.Path(__file__).resolve().parent
sys.path.insert(0, str(HERE))

WINDOW_FN = "k_thread_runtime_stats_all_get"
TRACE = re.compile(r"^Trace \d+: (0x[0-9a-f]+) \[[0-9a-f]+/([0-9a-f]+)/")
#: A line of an IN block: its address, and the instruction QEMU wrote there when it disassembles with
#: capstone (nothing when it writes the block's bytes as OBJD-T lines instead).
BLOCK_LINE = re.compile(r"^0x([0-9a-f]+):\s*(\S.*)?$")
OBJD = "OBJD-T: "
#: The RESULT word that counts a workload's operations.
PER_OP = {"put": "sent", "sub": "received", "rtt": "attempts"}

#: Source trees by a part of the path the debug line names, the first that matches winning.
PATH_OWNERS = (
    ("/vendor/zenoh-pico/", "zenoh-pico"),
    ("/zephyr/kernel/", "zephyr-kernel"),
    ("/zephyr/subsys/net/", "zephyr-net"),
    ("/zephyr/drivers/", "zephyr-drivers"),
    ("/zephyr/arch/", "zephyr-arch"),
    ("/zephyr/lib/", "zephyr-lib"),
    ("/deploy/zephyr-common/", "wz-glue"),
    ("/crates/wz-capi-pico/csrc/", "wz-glue"),
    ("/deploy/zephyr-mcu-speed/", "program"),
    ("picolibc", "libc"),
    ("/arm-zephyr-eabi/", "libc"),
    ("compiler-builtins", "rust-core"),
    ("/library/core/", "rust-core"),
    ("/library/alloc/", "rust-core"),
    ("/zephyr/", "zephyr-other"),
)
RUST_CORE = ("core", "alloc", "compiler_builtins", "std")
C_RUNTIME = re.compile(r"^(?:__aeabi_|__gnu_|__udiv|__div|__mod|__umod|__clz|__ctz|__popcount|"
                       r"mem(?:cpy|set|move|cmp)$|str(?:len|cmp|ncmp|chr|nlen)$)")


class Refused(Exception):
    """An input this cannot read: the message says which and why."""


def thumb_instructions(hexbytes: str) -> int:
    """The Thumb-2 instructions in a block's bytes, written in memory order as hex."""
    if len(hexbytes) % 4:
        raise Refused(f"a block of {len(hexbytes) // 2} byte(s) is no whole number of halfwords")
    count = 0
    i = 0
    while i < len(hexbytes):
        half = int(hexbytes[i + 2:i + 4] + hexbytes[i:i + 2], 16)
        i += 8 if (half & 0xF800) in (0xE800, 0xF000, 0xF800) else 4
        count += 1
    return count


def owner_of(name: str, path: str) -> str:
    """The owner of a function: the source tree its line names, else its Rust crate, else the C runtime."""
    for part, owner in PATH_OWNERS:
        if part in path:
            return owner
    crate = re.match(r"^<*([A-Za-z_][A-Za-z0-9_]*)::", name)
    if crate:
        first = crate.group(1)
        if first.startswith("wz_"):
            return "wz:" + first
        return "rust-core" if first in RUST_CORE else "rust-deps"
    if C_RUNTIME.match(name):
        return "libc"
    return "other"


class Symbols:
    """The functions of an image by address, from its nm listing, each with its owner."""

    def __init__(self, listing: str):
        rows = []
        for raw in listing.splitlines():
            head, _, path = raw.partition("\t")
            parts = head.split(None, 3)
            if len(parts) < 3:
                continue
            if len(parts) == 4 and re.fullmatch(r"[0-9a-f]+", parts[1]):
                addr, _size, kind, name = parts
            else:
                addr, kind, name = parts[0], parts[1], " ".join(parts[2:])
            if kind not in ("t", "T", "w", "W") or not re.fullmatch(r"[0-9a-f]+", addr):
                continue
            rows.append((int(addr, 16) & ~1, name, owner_of(name, path.strip())))
        if not rows:
            raise Refused("the nm listing holds no function")
        rows.sort()
        self.starts = [row[0] for row in rows]
        self.rows = rows

    def at(self, pc: int) -> tuple[str, str]:
        """The name and owner of the function that holds `pc`."""
        i = bisect.bisect_right(self.starts, pc) - 1
        if i < 0:
            return ("?", "other")
        return (self.rows[i][1], self.rows[i][2])

    def start_of(self, name: str) -> int:
        for addr, row_name, _ in self.rows:
            if row_name == name:
                return addr
        raise Refused(f"the image has no function {name}")


def window_counts(lines, window_start: int) -> tuple[dict[int, int], int, int]:
    """Instructions by block address over the window, the window's total, and the mismatches (a Trace
    line whose address is not that of the IN logged just before it). Refused: a Trace line of a block
    never logged, or a window not entered twice."""
    sizes: dict[str, int] = {}
    pending_pc = None
    pending_hex: list[str] = []
    pending_lines = 0
    in_block = False
    entries = 0
    by_pc: dict[int, int] = {}
    total = 0
    mismatches = 0
    for raw in lines:
        if raw.startswith("Trace "):
            found = TRACE.match(raw)
            if not found:
                raise Refused(f"a Trace line this cannot read: {raw.strip()[:80]}")
            ptr, pc = found.group(1), int(found.group(2), 16)
            if in_block:
                if pending_pc is not None and pending_pc != pc:
                    mismatches += 1
                sizes[ptr] = thumb_instructions("".join(pending_hex)) + pending_lines
                in_block = False
            if ptr not in sizes:
                raise Refused(f"block {ptr} at {pc:#x} ran with no IN logged for it (a log without -d in_asm?)")
            if pc == window_start:
                entries += 1
                if entries == 2:
                    return by_pc, total, mismatches
            if entries == 1:
                n = sizes[ptr]
                by_pc[pc] = by_pc.get(pc, 0) + n
                total += n
        elif raw.startswith("IN:"):
            in_block, pending_pc, pending_hex, pending_lines = True, None, [], 0
        elif in_block and raw.startswith(OBJD):
            pending_hex.append(raw[len(OBJD):].strip())
        elif in_block:
            found = BLOCK_LINE.match(raw)
            if found:
                if pending_pc is None:
                    pending_pc = int(found.group(1), 16)
                if found.group(2):
                    pending_lines += 1
    raise Refused(f"the window function was entered {entries} time(s), not twice")


def operations(console: str, workload: str) -> tuple[int, float]:
    """The operations of the window and its busy instructions, from the console's RESULT line."""
    import mcu_speed  # the console's reader; imported here, as mcu_speed.py imports this module

    result = mcu_speed.result_of(console, workload)
    if result is None:
        raise Refused(f"the console has no RESULT line of workload {workload}")
    net = mcu_speed.net_of(console)
    if net is None and mcu_speed.tagged(console, "NET"):
        raise Refused("the console's NET line does not hold every count of it: whether the guest's network "
                      "refused a frame is not known")
    if net is not None and net["processing_error"]:
        raise Refused(f"the guest's network refused {net['processing_error']} frame(s) in the cell, so its "
                      "window holds that work: run it at a lower rate")
    ops = result[PER_OP[workload]]
    if ops <= 0:
        raise Refused(f"the window did no operation ({PER_OP[workload]}=0)")
    busy = mcu_speed.instructions(result["busy_cycles"], result["hz"], 0)
    return ops, busy


def attribute(by_pc: dict[int, int], symbols: Symbols) -> tuple[dict[str, int], dict[tuple[str, str], int]]:
    """The window's instructions by owner and by function."""
    owners: dict[str, int] = {}
    functions: dict[tuple[str, str], int] = {}
    for pc, n in by_pc.items():
        name, owner = symbols.at(pc)
        owners[owner] = owners.get(owner, 0) + n
        functions[(owner, name)] = functions.get((owner, name), 0) + n
    return owners, functions


def short(name: str, width: int = 100) -> str:
    """A demangled name with its generic arguments folded, so its path and method read."""
    out = []
    depth = 0
    for ch in name:
        if ch == "<":
            depth += 1
            if depth == 1:
                out.append("<..")
            continue
        if ch == ">":
            depth = max(0, depth - 1)
            if depth == 0:
                out.append(">")
            continue
        if depth == 0:
            out.append(ch)
    text = "".join(out)
    return text if len(text) <= width else text[:width - 3] + "..."


# -- the heap's doors ----------------------------------------------------------------------------------------

#: The functions an allocation of the kernel heap passes through, each with its depth (a door is entered
#: from a shallower one or from the program), what it is, and how its symbol is known: the C name, or
#: the parts of a Rust symbol's mangled name, which every mangling writes as length-prefixed
#: identifiers. The kernel's doors carry the size (or the pointer freed) in their arguments; the
#: shallower ones carry no figure this reads, only the place they were called from. A door an image
#: does not have is not looked for.
DOORS = (
    # name, depth, kind, size from the arguments (r0..r3), the parts of its symbol
    ("z_malloc", 0, "wrap", None, ("=z_malloc",)),
    ("z_realloc", 0, "wrap", None, ("=z_realloc",)),
    ("z_free", 0, "wrap", None, ("=z_free",)),
    ("__rust_alloc", 0, "wrap", None, ("12__rust_alloc", "=__rust_alloc")),
    ("__rust_alloc_zeroed", 0, "wrap", None, ("19__rust_alloc_zeroed", "=__rust_alloc_zeroed")),
    ("__rust_realloc", 0, "wrap", None, ("14__rust_realloc", "=__rust_realloc")),
    ("__rust_dealloc", 0, "wrap", None, ("14__rust_dealloc", "=__rust_dealloc")),
    ("wz_heap::take_block", 0, "wrap", None, ("7wz_heap10take_block",)),
    ("wz_heap::give_block", 0, "wrap", None, ("7wz_heap10give_block",)),
    ("GlobalAlloc::alloc", 1, "wrap", None, ("11GlobalAlloc5alloc",)),
    ("GlobalAlloc::alloc_zeroed", 1, "wrap", None, ("11GlobalAlloc12alloc_zeroed",)),
    ("GlobalAlloc::realloc", 1, "wrap", None, ("11GlobalAlloc7realloc",)),
    ("GlobalAlloc::dealloc", 1, "wrap", None, ("11GlobalAlloc7dealloc",)),
    ("k_calloc", 2, "alloc", lambda r: r[0] * r[1], ("=k_calloc",)),
    ("k_realloc", 2, "alloc", lambda r: r[1], ("=k_realloc",)),
    ("k_malloc", 3, "alloc", lambda r: r[0], ("=k_malloc",)),
    ("k_aligned_alloc", 3, "alloc", lambda r: r[1], ("=k_aligned_alloc",)),
    ("z_thread_aligned_alloc", 3, "alloc", lambda r: r[1], ("=z_thread_aligned_alloc",)),
    ("k_free", 3, "free", None, ("=k_free",)),
)
#: The program's steps an allocation is told by: the last one entered before it. The window's
#: function is entered at its start and at its end.
MARKERS = (("z_config_default", "=z_config_default"), ("z_open", "=z_open"),
           ("z_declare", "^z_declare_"), (WINDOW_FN, "=" + WINDOW_FN))


def named(symbol: str, part: str) -> bool:
    """Whether a symbol is the one a part names: =NAME the whole name, ^PREFIX its start, else a run of
    its mangled identifiers."""
    if part.startswith("="):
        return symbol == part[1:]
    if part.startswith("^"):
        return symbol.startswith(part[1:])
    return part in symbol


def elf_functions(path: str) -> list[tuple[int, int, str]]:
    """The functions of a 32-bit little-endian ELF image: address (its Thumb bit cleared), size and raw
    symbol name, from its symbol table."""
    data = pathlib.Path(path).read_bytes()
    if data[:4] != b"\x7fELF" or data[4] != 1 or data[5] != 1:
        raise Refused(f"{path} is no 32-bit little-endian ELF image")
    shoff, = struct.unpack_from("<I", data, 0x20)
    shentsize, shnum = struct.unpack_from("<HH", data, 0x2E)
    sections = [struct.unpack_from("<IIIIIIIIII", data, shoff + i * shentsize) for i in range(shnum)]
    out = []
    for sec in sections:
        if sec[1] != 2:  # SHT_SYMTAB
            continue
        strtab = sections[sec[6]]
        names = data[strtab[4]:strtab[4] + strtab[5]]
        for off in range(sec[4], sec[4] + sec[5], 16):
            st_name, value, size, info = struct.unpack_from("<IIIB", data, off)
            if info & 0xF != 2:  # STT_FUNC
                continue
            end = names.index(b"\0", st_name)
            out.append((value & ~1, size, names[st_name:end].decode("utf-8", "replace")))
    if not out:
        raise Refused(f"{path} has no function in a symbol table (a stripped image?)")
    return out


class Doors:
    """The heap's doors and the program's steps of one image, by address."""

    def __init__(self, functions: list[tuple[int, int, str]]):
        self.doors: dict[int, tuple] = {}
        self.markers: dict[int, str] = {}
        for addr, size, symbol in functions:
            for name, depth, kind, size_of, parts in DOORS:
                if any(named(symbol, part) for part in parts):
                    self.doors[addr] = (name, depth, kind, size_of, addr, addr + max(size, 2))
            for name, part in MARKERS:
                if named(symbol, part):
                    self.markers[addr] = name
        if not any(door[2] == "alloc" for door in self.doors.values()):
            raise Refused("the image has none of the kernel heap's doors")

    def entries(self) -> list[int]:
        return sorted(set(self.doors) | set(self.markers))


def qemu_log_args(mode: str, image: str, log: str) -> list[str]:
    """QEMU's options that log a cell into LOG for read (exec) or allocs (alloc)."""
    if mode == "exec":
        return ["-d", "in_asm,exec,nochain", "-D", log]
    if mode == "alloc":
        ranges = ",".join(f"{addr:#x}+0x2" for addr in Doors(elf_functions(image)).entries())
        return ["-d", "cpu,exec,nochain", "-dfilter", ranges, "-D", log]
    raise Refused(f"no trace mode {mode}; the modes are exec and alloc")


REGISTER = re.compile(r"R(\d\d)=([0-9a-f]{8})")


def door_events(lines):
    """Each block entry the log holds, with the registers QEMU wrote under it: (address, r0..r15)."""
    pc = None
    regs: dict[int, int] = {}
    for raw in lines:
        if raw.startswith("Trace "):
            if pc is not None:
                yield pc, regs
            found = TRACE.match(raw)
            if not found:
                raise Refused(f"a Trace line this cannot read: {raw.strip()[:80]}")
            pc, regs = int(found.group(2), 16), {}
        elif pc is not None and raw.startswith("R"):
            for num, value in REGISTER.findall(raw):
                regs[int(num)] = int(value, 16)
    if pc is not None:
        yield pc, regs


def start_of_call(lr: int) -> int:
    """An address inside the call a return address follows (a bl is four bytes, a blx two)."""
    return lr - 2


def allocations(events, doors: Doors) -> list[dict]:
    """The kernel heap's allocations and frees, each with the step it was made in, the doors it went
    through, its size and the place its outermost door was called from. A door entered from inside a
    shallower door, or tail-called from one (the same return address), is part of that door's
    allocation; any other entry starts the next one."""
    out: list[dict] = []
    chain: list[tuple] = []
    stage = "boot"
    windows = 0
    for pc, regs in events:
        if pc in doors.markers:
            name = doors.markers[pc]
            if name == WINDOW_FN:
                windows += 1
                name = "window" if windows % 2 else "after-window"
            stage = name
            chain = []
            continue
        door = doors.doors.get(pc)
        if door is None:
            continue
        if any(n not in regs for n in (0, 1, 14)):
            raise Refused(f"the entry of {door[0]} carries no registers (a log without -d cpu?)")
        lr = regs[14] & ~1
        _, depth, kind, size_of, _, _ = door
        while chain:
            top, top_lr = chain[-1]
            if depth > top[1] and (top[4] <= start_of_call(lr) < top[5] or lr == top_lr):
                break
            chain.pop()
        if not chain:
            out.append({"stage": stage, "site": lr, "doors": [], "kind": None, "size": 0, "freed": 0})
        record = out[-1]
        record["doors"].append(door[0])
        if record["kind"] is None and kind != "wrap":
            record["kind"] = kind
            if kind == "alloc":
                record["size"] = size_of([regs.get(n, 0) for n in range(4)])
            else:
                record["freed"] = regs[0]
        chain.append((door, lr))
    return [r for r in out if r["kind"] is not None]


def allocs(args) -> int:
    for path in (args.log, args.nm, args.image):
        if not pathlib.Path(path).is_file():
            raise Refused(f"no file {path}")
    doors = Doors(elf_functions(args.image))
    symbols = Symbols(pathlib.Path(args.nm).read_text(encoding="utf-8", errors="replace"))
    with open(args.log, encoding="utf-8", errors="replace") as fh:
        records = allocations(door_events(fh), doors)
    made = [r for r in records if r["kind"] == "alloc"]
    freed = [r for r in records if r["kind"] == "free" and r["freed"]]
    print(f"{len(made)} allocation(s) of {sum(r['size'] for r in made)} byte(s) asked; "
          f"{len(freed)} free(s) of a block")
    groups: dict[tuple, list[int]] = {}
    for r in made:
        key = (r["stage"], symbols.at(start_of_call(r["site"]))[0], ">".join(r["doors"]))
        groups.setdefault(key, []).append(r["size"])
    print(f"{'step':<16} {'count':>5} {'bytes':>8}  site (the caller of the first door) / doors")
    for key, sizes in groups.items():
        shown = ",".join(str(s) for s in sizes[:6]) + (",..." if len(sizes) > 6 else "")
        print(f"{key[0]:<16} {len(sizes):>5} {sum(sizes):>8}  {short(key[1])} / {key[2]} [{shown}]")
    by_stage: dict[str, int] = {}
    for r in made:
        by_stage[r["stage"]] = by_stage.get(r["stage"], 0) + r["size"]
    print("by step: " + ", ".join(f"{stage} {n}" for stage, n in by_stage.items()))
    if args.tsv:
        rows = [f"{key[0]}\t{key[1]}\t{key[2]}\t{len(sizes)}\t{sum(sizes)}" for key, sizes in groups.items()]
        pathlib.Path(args.tsv).write_text("\n".join(rows) + "\n", encoding="utf-8")
    return 0


def read(args) -> int:
    for path in (args.trace, args.nm, args.console):
        if not pathlib.Path(path).is_file():
            raise Refused(f"no file {path}")
    symbols = Symbols(pathlib.Path(args.nm).read_text(encoding="utf-8", errors="replace"))
    ops, busy = operations(pathlib.Path(args.console).read_text(encoding="utf-8", errors="replace"),
                           args.workload)
    with open(args.trace, encoding="utf-8", errors="replace") as fh:
        by_pc, total, mismatches = window_counts(fh, symbols.start_of(args.window))
    owners, functions = attribute(by_pc, symbols)
    print(f"window: {total} instructions over {ops} operation(s), {total / ops:.0f} an operation; "
          f"the console's busy instructions {busy:.0f} ({busy / ops:.0f} an operation)")
    if mismatches:
        print(f"note: {mismatches} Trace line(s) named another address than the IN before them")
    print(f"{'owner':<28} {'per op':>10} {'share':>7}")
    for owner, n in sorted(owners.items(), key=lambda kv: -kv[1]):
        print(f"{owner:<28} {n / ops:>10.1f} {n / total:>7.1%}")
    print(f"\n{'per op':>10}  owner / function")
    for (owner, name), n in sorted(functions.items(), key=lambda kv: -kv[1])[:args.top]:
        print(f"{n / ops:>10.1f}  {owner} / {short(name)}")
    if args.tsv:
        rows = [f"owner\t{owner}\t\t{n / ops:.3f}" for owner, n in owners.items()]
        rows += [f"function\t{owner}\t{name}\t{n / ops:.3f}" for (owner, name), n in functions.items()]
        pathlib.Path(args.tsv).write_text("\n".join(rows) + "\n", encoding="utf-8")
    return 0


def load_tsv(path: str) -> tuple[dict[str, float], dict[tuple[str, str], float]]:
    """The rows a `read` wrote: each owner's and each function's instructions per operation."""
    if not pathlib.Path(path).is_file():
        raise Refused(f"no file {path}")
    owners: dict[str, float] = {}
    functions: dict[tuple[str, str], float] = {}
    for raw in pathlib.Path(path).read_text(encoding="utf-8").splitlines():
        parts = raw.split("\t")
        if len(parts) != 4:
            raise Refused(f"{path}: a row of {len(parts)} field(s), not 4")
        kind, owner, name, value = parts
        if kind == "owner":
            owners[owner] = float(value)
        elif kind == "function":
            functions[(owner, name)] = float(value)
        else:
            raise Refused(f"{path}: a row of kind {kind}")
    return owners, functions


def compare(args) -> int:
    w_owners, w_functions = load_tsv(args.w)
    p_owners, _ = load_tsv(args.p)
    print(f"{'owner':<28} {'W':>10} {'P':>10} {'W - P':>10}")
    for owner in sorted(set(w_owners) | set(p_owners),
                        key=lambda o: (p_owners.get(o, 0.0) - w_owners.get(o, 0.0), o)):
        w, p = w_owners.get(owner, 0.0), p_owners.get(owner, 0.0)
        print(f"{owner:<28} {w:>10.1f} {p:>10.1f} {w - p:>+10.1f}")
    w_sum, p_sum = sum(w_owners.values()), sum(p_owners.values())
    print(f"{'all':<28} {w_sum:>10.1f} {p_sum:>10.1f} {w_sum - p_sum:>+10.1f}")
    print(f"\n{'W per op':>10}  owner / function")
    for (owner, name), n in sorted(w_functions.items(), key=lambda kv: -kv[1])[:args.top]:
        print(f"{n:>10.1f}  {owner} / {short(name)}")
    return 0


# -- selftest ------------------------------------------------------------------------------------------------

def selftest() -> int:
    failures = []

    def expect(what: str, ok: bool) -> None:
        if not ok:
            failures.append(what)

    def refused(what: str, call) -> None:
        try:
            call()
        except Refused:
            return
        failures.append(what)

    expect("two 16-bit instructions", thumb_instructions("80b50020") == 2)
    expect("a 32-bit instruction is one", thumb_instructions("4ff0aa01") == 1)
    expect("a bl (0xf000 0xf800) is one", thumb_instructions("00f000f8") == 1)
    expect("0xe800 starts a 32-bit instruction", thumb_instructions("2de9f041") == 1)
    expect("0xe000 (b.n) is a 16-bit one", thumb_instructions("00e0") == 1)
    refused("an odd byte count is refused", lambda: thumb_instructions("80b500"))

    listing = "\n".join([
        "00001000 00000010 T k_thread_runtime_stats_all_get\t/z/zephyr/kernel/usage.c:1",
        "00001010 00000020 T _z_trigger_push\t/w/vendor/zenoh-pico/src/session/push.c:25",
        "00001030 00000020 t <wz_capi_coop::engine::Session<X>>::read",
        "00001050 00000020 T z_impl_zsock_recvfrom\t/z/zephyr/subsys/net/lib/sockets/sockets.c:496",
        "00001070 00000020 T memcpy",
        "00001090 00000020 t core::slice::copy",
        "000010b0 00000020 t heapless::vec::push",
        "000010d1 00000020 T wz_os_mutex_lock\t/w/deploy/zephyr-common/wz_os_zephyr.c:46",
        "00000000 a nothing_absolute",
    ])
    symbols = Symbols(listing)
    expect("a C function owned by its tree", symbols.at(0x1012) == ("_z_trigger_push", "zenoh-pico"))
    expect("a Rust function owned by its crate", symbols.at(0x1030)[1] == "wz:wz_capi_coop")
    expect("the network stack", symbols.at(0x1050)[1] == "zephyr-net")
    expect("the C runtime by name", symbols.at(0x1070)[1] == "libc")
    expect("core is rust-core", symbols.at(0x1090)[1] == "rust-core")
    expect("another crate is rust-deps", symbols.at(0x10b0)[1] == "rust-deps")
    expect("a Thumb symbol's bit 0 masked", symbols.at(0x10d0)[1] == "wz-glue")
    expect("an absolute symbol is no function", all(row[1] != "nothing_absolute" for row in symbols.rows))

    def block(ptr: str, pc: int, hexbytes: str, ran: int) -> list[str]:
        head = ["----------------", "IN: f", f"0x{pc:08x}:  ", OBJD + hexbytes, ""]
        return head + [rerun(ptr, pc)] * ran

    def rerun(ptr: str, pc: int) -> str:
        return f"Trace 0: {ptr} [00800400/{pc:016x}/00000110/ff022200] f"

    log = (block("0xa0", 0x1030, "80b5", 3)  # before the window: not counted
           + block("0xa1", 0x1000, "80b50020", 1)  # the window opens: 2 instructions, counted
           + block("0xa2", 0x1010, "4ff0aa0100f000f8", 2)  # 2 instructions, twice
           + block("0xa3", 0x1050, "80b580b580b5", 1)  # 3 instructions
           + [rerun("0xa2", 0x1010)]
           + block("0xa2", 0x1070, "80b5", 1)  # the pointer reused for another block: 1 instruction
           + [rerun("0xa1", 0x1000)]  # the window closes
           + [rerun("0xa3", 0x1050)] * 5)  # after it: not counted
    by_pc, total, mismatches = window_counts(log, 0x1000)
    expect("the window's total", total == 2 + 6 + 3 + 1)
    expect("the window's opening block is counted", by_pc.get(0x1000) == 2)
    expect("a block run three times in the window", by_pc.get(0x1010) == 6)
    expect("a reused pointer counts its new block", by_pc.get(0x1070) == 1)
    expect("nothing before or after the window", 0x1030 not in by_pc and by_pc.get(0x1050) == 3)
    expect("no mismatch", mismatches == 0)
    owners, functions = attribute(by_pc, symbols)
    expect("owners add up to the total", sum(owners.values()) == total)
    expect("zenoh-pico's share", owners.get("zenoh-pico") == 6
           and functions[("zenoh-pico", "_z_trigger_push")] == 6)
    refused("a window entered once is refused", lambda: window_counts(log[:-6], 0x1000))
    refused("a block never logged is refused", lambda: window_counts([rerun("0xff", 0x1000)], 0x1000))

    # The blocks of a log QEMU writes with capstone: one line an instruction.
    cap = ["----------------", "IN: f", "0x00001000:  b580       push {r7, lr}", "0x00001002:  2000       movs r0, #0",
           "", rerun("0xb1", 0x1000), rerun("0xb1", 0x1000)]
    expect("a capstone block counts its lines", window_counts(cap, 0x1000)[1] == 2)

    # The heap's doors, read from an image's symbol table.
    def elf(symbols: list[tuple[int, int, str]]) -> bytes:
        strtab = b"\0" + b"".join(name.encode() + b"\0" for _, _, name in symbols)
        symtab = bytes(16)
        at = 1
        for addr, size, name in symbols:
            symtab += struct.pack("<IIIBBH", at, addr, size, 0x12, 0, 1)
            at += len(name) + 1
        body_at = 52
        sh_at = body_at + len(strtab) + len(symtab)
        head = (b"\x7fELF\x01\x01\x01" + bytes(9) + struct.pack("<HHIIIIIHHHHHH", 2, 40, 1, 0, 0, sh_at, 0, 52,
                                                                    0, 0, 40, 3, 0))
        sections = bytes(40)
        sections += struct.pack("<IIIIIIIIII", 0, 3, 0, 0, body_at, len(strtab), 0, 0, 1, 0)
        sections += struct.pack("<IIIIIIIIII", 0, 2, 0, 0, body_at + len(strtab), len(symtab), 1, 0, 4, 16)
        return head + strtab + symtab + sections

    image_symbols = [
        (0x2001, 0x20, "_RNvCsX_7wz_heap10take_block"),
        (0x2101, 0x40, "_RNvXs1_CsY_17wz_runtime_zephyrNtB5_15ZephyrAllocator"
                       "NtNtNtCsZ_4core5alloc6global11GlobalAlloc5alloc"),
        (0x2201, 0x40, "k_malloc"),
        (0x2301, 0x20, "k_free"),
        (0x2401, 0x20, "z_open"),
        (0x2501, 0x20, "z_declare_background_subscriber"),
        (0x2601, 0x20, "k_calloc"),
        (0x2701, 0x20, WINDOW_FN),
    ]
    with tempfile.TemporaryDirectory() as tmp:
        path = pathlib.Path(tmp) / "i.elf"
        path.write_bytes(elf(image_symbols))
        functions = elf_functions(str(path))
        expect("the symbol table's functions, the Thumb bit cleared",
               (0x2000, 0x20, "_RNvCsX_7wz_heap10take_block") in functions and len(functions) == len(image_symbols))
        doors = Doors(functions)
        expect("a Rust door known by its mangled identifiers", doors.doors[0x2000][0] == "wz_heap::take_block"
               and doors.doors[0x2100][0] == "GlobalAlloc::alloc")
        expect("the steps", doors.markers == {0x2400: "z_open", 0x2500: "z_declare", 0x2700: WINDOW_FN})
        argv = qemu_log_args("alloc", str(path), "/l")
        expect("the alloc log filters on every door's and step's first halfword",
               argv[argv.index("-dfilter") + 1].split(",")[0] == "0x2000+0x2"
               and argv[argv.index("-d") + 1] == "cpu,exec,nochain" and argv[-2:] == ["-D", "/l"])
        expect("the exec log", qemu_log_args("exec", str(path), "/l") == ["-d", "in_asm,exec,nochain", "-D", "/l"])
        refused("another trace mode is refused", lambda: qemu_log_args("both", str(path), "/l"))
        (pathlib.Path(tmp) / "x").write_bytes(b"not an image")
        refused("a file that is no image is refused", lambda: elf_functions(str(pathlib.Path(tmp) / "x")))
        refused("an image with no heap door is refused", lambda: Doors([(0x10, 4, "main")]))

        def enter(pc: int, lr: int, r0: int = 0, r1: int = 0) -> list[str]:
            return [f"Trace 0: 0x1 [00800400/{pc:016x}/00000110/ff022200] f",
                    f"R00={r0:08x} R01={r1:08x} R02=00000000 R03=00000000",
                    f"R12=00000000 R13=20000000 R14={lr | 1:08x} R15={pc:08x}"]

        log2 = (enter(0x2400, 0x9000)  # z_open
                + enter(0x2000, 0x3010, 4, 24) + enter(0x2100, 0x3010, 4, 24) + enter(0x2200, 0x3010, 24)
                + enter(0x2000, 0x3010, 16, 4096) + enter(0x2100, 0x3010, 16, 4096)
                + enter(0x2200, 0x2110, 4116)  # the aligned path: called from inside the allocator
                + enter(0x2200, 0x3020, 100)  # a C caller of its own
                + enter(0x2500, 0x9010)  # z_declare_*
                + enter(0x2600, 0x3030, 3, 8) + enter(0x2200, 0x2610, 24)  # k_calloc calls k_malloc
                + enter(0x2300, 0x3040, 0x20001000)
                + enter(0x2700, 0x9020) + enter(0x2200, 0x3050, 8) + enter(0x2700, 0x9030))
        records = allocations(door_events(log2), doors)
        made = [(r["stage"], r["site"], r["size"], ">".join(r["doors"])) for r in records if r["kind"] == "alloc"]
        expect("a tail-called chain is one allocation of the kernel's size",
               made[0] == ("z_open", 0x3010, 24, "wz_heap::take_block>GlobalAlloc::alloc>k_malloc"))
        expect("the next entry from the same place is the next allocation",
               made[1] == ("z_open", 0x3010, 4116, "wz_heap::take_block>GlobalAlloc::alloc>k_malloc"))
        expect("a kernel door entered from the program", made[2] == ("z_open", 0x3020, 100, "k_malloc"))
        expect("k_calloc's size, and the k_malloc it calls is part of it",
               made[3] == ("z_declare", 0x3030, 24, "k_calloc>k_malloc"))
        expect("an allocation in the window", made[4] == ("window", 0x3050, 8, "k_malloc") and len(made) == 5)
        expect("a free", [r["freed"] for r in records if r["kind"] == "free"] == [0x20001000])
        refused("a door's entry without registers is refused",
                lambda: allocations(door_events([enter(0x2200, 0x3020)[0]]), doors))

    console = ("MCU-SPEED RESULT workload=sub size=8 received=4 bytes=32 window_cycles=100 "
               "busy_cycles=2500 hz=25000000 total=9\r\n")
    ops, busy = operations(console, "sub")
    expect("the sub cell's operations are the samples received", ops == 4 and abs(busy - 100000) < 1e-6)
    refused("a console without the workload's RESULT is refused", lambda: operations(console, "put"))
    import mcu_speed  # imported here, as `operations` does

    net_line = f"MCU-SPEED NET {' '.join(f'{key}=3' for key in mcu_speed.NET_KEYS)}\r\n"
    # Red if a line short of a count is read as a network that refused nothing.
    refused("a window whose NET line is short of a count is refused",
            lambda: operations(console + net_line.replace("processing_error=3", ""), "sub"))
    refused("a window over frames the guest's network refused is refused",
            lambda: operations(console + net_line, "sub"))
    expect("a window over a network that refused nothing is read",
           operations(console + net_line.replace("processing_error=3", "processing_error=0"), "sub")[0] == 4)
    expect("generics folded", short("<wz_capi_coop::engine::Session<A, B<C>>>::read") == "<..>::read")

    with tempfile.TemporaryDirectory() as tmp:
        root = pathlib.Path(tmp)
        (root / "t").write_text("\n".join(log) + "\n", encoding="utf-8")
        (root / "nm").write_text(listing + "\n", encoding="utf-8")
        (root / "c").write_text(console, encoding="utf-8")
        args = argparse.Namespace(trace=str(root / "t"), nm=str(root / "nm"), console=str(root / "c"),
                                  workload="sub", window=WINDOW_FN, top=5, tsv=str(root / "w.tsv"))
        expect("a read exits 0", read(args) == 0)
        owners_back, functions_back = load_tsv(str(root / "w.tsv"))
        expect("the TSV holds each owner per operation", abs(owners_back["zenoh-pico"] - 6 / 4) < 1e-6)
        expect("the TSV holds each function", ("zephyr-net", "z_impl_zsock_recvfrom") in functions_back)
        expect("a compare exits 0",
               compare(argparse.Namespace(w=str(root / "w.tsv"), p=str(root / "w.tsv"), top=3)) == 0)

    for what in failures:
        print(f"selftest FAIL: {what}")
    print(f"selftest: {'FAIL' if failures else 'OK'}")
    return 1 if failures else 0


def main(argv: list[str]) -> int:
    if argv == ["--selftest"]:
        return selftest()
    parser = argparse.ArgumentParser(description=__doc__.split("\n\n")[0])
    sub = parser.add_subparsers(dest="cmd", required=True)
    r = sub.add_parser("read")
    r.add_argument("--trace", required=True)
    r.add_argument("--nm", required=True)
    r.add_argument("--console", required=True)
    r.add_argument("--workload", required=True, choices=sorted(PER_OP))
    r.add_argument("--window", default=WINDOW_FN)
    r.add_argument("--top", type=int, default=30)
    r.add_argument("--tsv", default="")
    a = sub.add_parser("allocs")
    a.add_argument("--log", required=True)
    a.add_argument("--image", required=True)
    a.add_argument("--nm", required=True)
    a.add_argument("--tsv", default="")
    c = sub.add_parser("compare")
    c.add_argument("--w", required=True)
    c.add_argument("--p", required=True)
    c.add_argument("--top", type=int, default=30)
    args = parser.parse_args(argv)
    try:
        return {"read": read, "allocs": allocs, "compare": compare}[args.cmd](args)
    except Refused as why:
        print(f"mcu_profile: refused: {why}", file=sys.stderr)
        return 2


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))

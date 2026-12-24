#!/usr/bin/env python3
# SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
# SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
"""R<landing> (no register item) -- what a Zephyr image's fatal error was, and in which function, read from
its console and its ELF.

    zephyr_fault.py ELF CONSOLE
    zephyr_fault.py --selftest

A Zephyr image built without its logger prints the registers of a fatal error and neither the reason nor
a function: the kernel's "ZEPHYR FATAL ERROR" line goes to the logger alone, and the line it does print,
"Faulting instruction address", is the same for a fault of the CPU and for a call of the kernel's own
k_panic(). A lane that boots such an image deletes the image with its verdict, so the address names nothing
afterwards. This reads both while the image is there.

A Cortex-M kernel raises its own fatal errors by the instruction "svc 2" (ARCH_EXCEPT of
include/zephyr/arch/arm/error.h) with the reason in r0, and the exception returns to the instruction after
it. So the two bytes before the dumped pc tell the two apart: "svc 2" there is the kernel's own error and r0
its reason; anything else is an exception of the CPU at pc, whose r0 is the program's.

It prints what it read and exits 0, also when the console holds no fatal error; 2 when an input could not
be read. It judges nothing: the caller's verdict stays the console's sentinel.
"""

from __future__ import annotations

import contextlib
import io
import pathlib
import re
import shutil
import struct
import subprocess
import sys
import tempfile

sys.path.insert(0, str(pathlib.Path(__file__).resolve().parent))
import elf_facts  # noqa: E402  (a sibling: the sections of an ELF)

# enum k_fatal_error_reason (include/zephyr/fatal_types.h).
REASONS = {
    0: "K_ERR_CPU_EXCEPTION",
    1: "K_ERR_SPURIOUS_IRQ",
    2: "K_ERR_STACK_CHK_FAIL",
    3: "K_ERR_KERNEL_OOPS",
    4: "K_ERR_KERNEL_PANIC",
}
# "svc 2" as Thumb encodes it; 2 is _SVC_CALL_RUNTIME_EXCEPT.
SVC_RUNTIME_EXCEPT = b"\x02\xdf"

R0 = re.compile(r"r0/a1:\s+0x([0-9a-fA-F]{8})")
LR = re.compile(r"r14/lr:\s+0x([0-9a-fA-F]{8})")
PC = re.compile(r"Faulting instruction address \(r15/pc\): 0x([0-9a-fA-F]{8})")

# The tool of an image's own toolchain, as its build recorded it.
CACHED_TOOL = re.compile(r"^CMAKE_ADDR2LINE:[A-Z]+=(.+)$", re.MULTILINE)
TOOLS_ON_PATH = ("arm-zephyr-eabi-addr2line", "arm-none-eabi-addr2line", "llvm-addr2line")


def registers(console: str) -> tuple[int, int, int] | None:
    """r0, lr and pc of the first fatal error the console holds: a later one is a consequence of it."""
    pc = PC.search(console)
    if pc is None:
        return None
    before = console[: pc.start()]
    r0, lr = R0.findall(before), LR.findall(before)
    if not r0 or not lr:
        return None
    return int(r0[-1], 16), int(lr[-1], 16), int(pc.group(1), 16)


def bytes_before(data: bytes, address: int, count: int) -> bytes | None:
    """The code bytes that end at address, or None where no code section of the file holds them."""
    for section in elf_facts.sections(data):
        if not section.flags & elf_facts.SHF_EXECINSTR:
            continue
        at = address - count - section.addr
        if 0 <= at and at + count <= section.size:
            return elf_facts.section_bytes(data, section)[at : at + count]
    return None


def addr2line_of(elf: pathlib.Path) -> str | None:
    """The addr2line of the build the image lies in (<build>/zephyr/zephyr.elf), else one on the PATH."""
    cache = elf.resolve().parent.parent / "CMakeCache.txt"
    if cache.is_file():
        found = CACHED_TOOL.search(cache.read_text(encoding="utf-8", errors="replace"))
        if found is not None and pathlib.Path(found.group(1)).is_file():
            return found.group(1)
    return next((tool for tool in TOOLS_ON_PATH if shutil.which(tool)), None)


def run_tool(tool: str, elf: pathlib.Path, address: int) -> tuple[int, str, str]:
    done = subprocess.run([tool, "-f", "-i", "-C", "-p", "-e", str(elf), hex(address)],
                          capture_output=True, text=True, check=False)
    return done.returncode, done.stdout, done.stderr


def answered(tool: str, code: int, out: str, err: str) -> str:
    """The function a run of addr2line named, its inlined frames, a line each, on one."""
    if code != 0:
        return f"unnamed ({tool} exited {code}: {err.strip()})"
    return " ".join(out.split()) or "unnamed"


def describe(console: str, data: bytes, name) -> list[str]:
    """What the console's first fatal error was, in lines; name answers the function an address lies in."""
    read = registers(console)
    if read is None:
        return ["the console holds no register dump of a fatal error"]
    r0, lr, pc = read
    before = bytes_before(data, pc, len(SVC_RUNTIME_EXCEPT))
    if before == SVC_RUNTIME_EXCEPT:
        at = pc - len(SVC_RUNTIME_EXCEPT)
        what = f"the kernel's own fatal error (svc 2), reason {r0}: {REASONS.get(r0, 'not in this list')}"
    elif before is None:
        at = pc
        what = "pc lies in no code section of the image: a jump to a bad address"
    else:
        at = pc
        what = "an exception of the CPU, not a call of k_panic()"
    # lr of a Thumb caller is odd and names the instruction after the call.
    return [what, f"pc 0x{pc:08x}: {name(at)}", f"lr 0x{lr:08x}: {name(max((lr & ~1) - 2, 0))}"]


def report(elf: pathlib.Path, console: pathlib.Path, run) -> int:
    """Print what the console's fatal error was; run answers for addr2line as run_tool does."""
    try:
        data = elf.read_bytes()
        tool = addr2line_of(elf)

        def name(address: int) -> str:
            if tool is None:
                return "unnamed (no addr2line for the image)"
            return answered(tool, *run(tool, elf, address))

        lines = describe(console.read_text(encoding="utf-8", errors="replace"), data, name)
    except (OSError, elf_facts.ElfError) as err:
        print(f"  zephyr-fault: not read: {err}", file=sys.stderr)
        return 2
    for line in lines:
        print(f"  zephyr-fault: {line}")
    return 0


def _fixture_elf(address: int, code: bytes) -> bytes:
    """A 32-bit little-endian ELF of one code section."""
    names = b"\x00.text\x00.shstrtab\x00"
    code_at, names_at = 52, 52 + len(code)
    headers_at = names_at + len(names)
    head = b"\x7fELF\x01\x01\x01" + bytes(9) + struct.pack(
        "<HHIIIIIHHHHHH", 2, 40, 1, address, 0, headers_at, 0, 52, 0, 0, 40, 3, 2)
    rows = struct.pack("<10I", *([0] * 10))
    rows += struct.pack("<10I", 1, 1, 6, address, code_at, len(code), 0, 0, 2, 0)
    rows += struct.pack("<10I", 7, 3, 0, 0, names_at, len(names), 0, 0, 1, 0)
    return head + code + names + rows


def _fixture_console(r0: int, lr: int, pc: int) -> str:
    return (f"image: boot ok\r\nr0/a1:  0x{r0:08x}  r1/a2:  0x20036e98  r2/a3:  0x00000001\r\n"
            f"r3/a4:  0x00000004 r12/ip:  0x20036ea4 r14/lr:  0x{lr:08x}\r\n xpsr:  0x21000000\r\n"
            f"Faulting instruction address (r15/pc): 0x{pc:08x}\r\n")


def selftest() -> int:
    passed = failed = 0

    def expect(what: str, holds: bool) -> None:
        nonlocal passed, failed
        passed, failed = passed + holds, failed + (not holds)
        if not holds:
            print(f"  zephyr-fault selftest FAIL: {what}", file=sys.stderr)

    def name(address: int) -> str:
        return f"<{address:#x}>"

    # nop; svc 2; nop; svc 3; nop
    elf = _fixture_elf(0x9000, b"\x00\xbf\x02\xdf\x00\xbf\x03\xdf\x00\xbf")
    lines = describe(_fixture_console(4, 0x9003, 0x9004), elf, name)
    expect("an svc 2 before pc is the kernel's own error, named by the reason in r0 and at the svc",
           "K_ERR_KERNEL_PANIC" in lines[0] and "reason 4" in lines[0] and lines[1] == "pc 0x00009004: <0x9002>")
    expect("lr names the call before it, its Thumb bit off", lines[2] == "lr 0x00009003: <0x9000>")
    expect("a stack overflow is told from a panic by the reason",
           "K_ERR_STACK_CHK_FAIL" in describe(_fixture_console(2, 0x9003, 0x9004), elf, name)[0])
    expect("a reason the kernel's header does not list is printed as its number",
           "reason 9" in describe(_fixture_console(9, 0x9003, 0x9004), elf, name)[0])
    lines = describe(_fixture_console(4, 0x9003, 0x9002), elf, name)
    expect("4 in r0 with no svc before pc is a CPU exception at pc, no panic",
           "exception of the CPU" in lines[0] and "K_ERR" not in lines[0] and lines[1] == "pc 0x00009002: <0x9002>")
    expect("another svc number is not the kernel's fatal error",
           "exception of the CPU" in describe(_fixture_console(4, 0x9003, 0x9008), elf, name)[0])
    expect("a pc outside the code is said to be so",
           "no code section" in describe(_fixture_console(4, 0x9003, 0x20000000), elf, name)[0]
           and "no code section" in describe(_fixture_console(4, 0x9003, 0x9000), elf, name)[0])
    first = _fixture_console(4, 0x9003, 0x9004)
    expect("of two fatal errors the first is read",
           describe(first + _fixture_console(2, 0x9003, 0x9002), elf, name) == describe(first, elf, name))
    expect("a console with no dump, or one cut before its registers, names nothing",
           describe("image: boot ok\r\n", elf, name) == ["the console holds no register dump of a fatal error"]
           and registers("Faulting instruction address (r15/pc): 0x00009004") is None)
    found = CACHED_TOOL.search("CMAKE_AR:FILEPATH=/x/ar\nCMAKE_ADDR2LINE:FILEPATH=/x/addr2line\n")
    expect("the build's own addr2line is read from its cache",
           found is not None and found.group(1) == "/x/addr2line"
           and CACHED_TOOL.search("CMAKE_ADDR2LINE-ADVANCED:INTERNAL=1\n") is None)
    with tempfile.TemporaryDirectory() as made:
        build = pathlib.Path(made)
        (build / "zephyr").mkdir()
        image, console, tool = build / "zephyr" / "zephyr.elf", build / "console", build / "addr2line"
        image.write_bytes(elf)
        console.write_bytes(first.encode())
        (build / "CMakeCache.txt").write_text(f"CMAKE_ADDR2LINE:FILEPATH={tool}\n", encoding="utf-8")
        tool.write_text("", encoding="utf-8")

        def ran(by: str, of: pathlib.Path, address: int) -> tuple[int, str, str]:
            return 0, f"{by == str(tool) and of == image} {address:#x}\n (inlined by) g\n", ""

        said = io.StringIO()
        with contextlib.redirect_stdout(said):
            code = report(image, console, ran)
        expect("an image and its console are read by the build's own tool, an inlined frame on one line",
               code == 0 and said.getvalue().splitlines()[1:] == [
                   "  zephyr-fault: pc 0x00009004: True 0x9002 (inlined by) g",
                   "  zephyr-fault: lr 0x00009003: True 0x9000 (inlined by) g"])
        expect("a tool that fails is said to have failed, with what it said; one that says nothing names nothing",
               answered("a2l", 1, "", "no such file\n") == "unnamed (a2l exited 1: no such file)"
               and answered("a2l", 0, "\n", "") == "unnamed")
        with contextlib.redirect_stderr(io.StringIO()):
            expect("an image that is not there, or is no ELF, is refused",
                   report(build / "none", console, ran) == 2 and report(console, console, ran) == 2)
    print(f"  zephyr-fault selftest: {passed}/{passed + failed} arm(s) pass")
    return 1 if failed else 0


def main(argv: list[str]) -> int:
    if argv == ["--selftest"]:
        return selftest()
    if len(argv) != 2 or argv[0].startswith("-"):
        print(__doc__, file=sys.stderr)
        return 64
    return report(pathlib.Path(argv[0]), pathlib.Path(argv[1]), run_tool)


if __name__ == "__main__":
    import tool_memory

    tool_memory.hold(__file__)
    sys.exit(main(sys.argv[1:]))

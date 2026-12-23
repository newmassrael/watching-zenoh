/*
 * SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
 * SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
 *
 * The unwind tables of the library without `std` on Linux, out of its loaded image
 * (`crates/.cargo/capi-discard-unwind-tables.toml`). Nothing reads them at run time: the library
 * aborts on a panic and starts no unwind, a foreign unwind entering it already finds frames
 * without tables, and it links no backtrace. docs/c-abi-size-diet.md T7 holds the argument.
 *
 * They are not dropped: every `.eh_frame` input section goes into `.wz_eh_frame`, an output
 * section that is not loaded (INFO), at address 0, so a pointer in it relative to its own place
 * still names the code. The package moves it into the library's debug file as `.debug_frame`,
 * the frame descriptions a debugger and a profiler's call graph read there
 * (scripts/lib/unwind_debug_frame.py), and leaves the library without it. The descriptions are
 * in `.eh_frame` and not `.debug_frame` even for functions that never unwind: a module with one
 * function that keeps a personality routine writes those of all its functions there, and the
 * prebuilt `core` and `alloc` carry theirs there.
 *
 * INSERT keeps the linker's own script. The first statement precedes that script's `.eh_frame`
 * statement among the sections after `.comment`, which every library here has (the compiler's
 * name), so every `.eh_frame` input section is matched here first; the second drops
 * `.eh_frame_hdr`, which lld writes empty, with a PT_GNU_EH_FRAME, when the input has none left
 * and the driver asks for it. GNU ld and lld (18.1.3, and 23.1.5 of the toolchain) both honour it,
 * and the loaded image is the one a discard of the tables gives; mold takes no SECTIONS command
 * and refuses the link.
 */
SECTIONS
{
  .wz_eh_frame 0 (INFO) : { KEEP(*(.eh_frame)) KEEP(*(.eh_frame.*)) }
}
INSERT AFTER .comment;
SECTIONS
{
  /DISCARD/ : { *(.eh_frame_hdr) }
}
INSERT AFTER .text;

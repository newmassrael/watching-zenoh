#!/usr/bin/env python3
# SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
# SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
#
# The gate is its port, run as scripts/wz-verify.sh stack_frame_gate by every
# caller of the gate. This file stays for --check, which reads an ELF a build
# made, a driver's work the port refuses, and for the modules that import it
# until they are ported: kit-lane.sh, lib/capability_cost_gate.py,
# lib/image_top_report.py, lib/resource_budget_gate.py, lib/stack_bound_gate.py.

"""R3320 (no register item) -- no stack frame of a final MCU image may be larger
than half the stack the image declares for its task.

## What was missing

A task's stack is a number the image declares, and a function's frame is a number
only the compiler knows. Nothing compared them. Round 3318 is the case: the lwIP
socket state (24.7 KB, the receive queue) went through a `MaybeUninit` local and a
copy out, and the FreeRTOS demo's task function, whose frame was 4,816 bytes,
became a 28,056-byte frame on a 16 KiB task stack. The image printed its first
line and never booted. The runtime check that exists for a stack (the peak a
QEMU lane reads back) cannot see this: the overflow happens before the lane has a
peak to read, and the symptom is a 30 s timeout that names nothing.

## What is held

For each image in `IMAGES` this reads the declared stack out of the image's own
source (the constant the task is created with, not a number restated here), reads
the frame of every function out of the linked ELF's disassembly, and fails when
any single frame exceeds `BUDGET_NUM / BUDGET_DEN` of the stack: a frame that
takes half the stack leaves the rest for its whole call chain, which no
measurement of the callees can make up. The entry function of the task must be
found with a frame, so a renamed task is a finding and not a pass.

## The worst chain (storage-policy D5)

A frame bound does not see a deep chain of small frames. For an image that commits a `peak`
this also reads the call graph of the same disassembly and takes the deepest chain of direct
calls under the thread's entry, the polled tasks of the executor included ([`worst_chain`]).
It fails when that chain is over the declared stack, and when it is further from the committed
figure than [`PEAK_TOLERANCE`], so a change that moves the stack is a recorded change and not a
number nobody looked at. It is not a bound: a call through a register is not followed (the count
on the path is printed), and a path the graph has that no run takes is counted.

## How a frame is read

The compiler lowers the stack pointer in a function's first few instructions, and
this adds what it finds there: the registers a `push` saves, `sub sp, #N`, and the
`movw`/`movt` pair behind `sub sp, sp, rN` that a frame too large for an immediate
needs. It is a reading of the prologue, not an analysis of the call graph: it does
not follow a callee's frame, and a frame built by an instruction pattern it does
not know reads as 0. The selftest holds each pattern it does know, and the
population check holds the other side, an image that yields almost no frames is
refused (a disassembly this does not understand is not an image with small
frames).

The same reader reads a host library's prologues, x86_64's and AArch64's, for the
capability gate's `--frames` (scripts/lib/capability_cost_gate.py), which prints the
frame of each function a name begins: on x86_64 the registers `push` saves, `sub
$N, %rsp`, and the `add` of a negative immediate that is the short form of 128; on
AArch64 the pair stored below sp with the pointer written back (`stp x29, x30, [sp,
#-N]!`) and `sub sp, sp, #N` in its shifted form too (`lsl #12`). A frame larger
than a page is lowered a page at a time, each page touched by a store of zero
before the next, so that the guard page below the stack is met in order. Unrolled,
each page is a `sub` and a store, and the stores do not count against the
instructions read; past a few pages it is a loop down to a limit set below sp
first, and the frame takes the limit and not the loop's `sub` of a page again. On
x86_64 the return address the caller's `call` pushed is not in the frame: it is
the caller's instruction, and the reading is of the function's own.

## Modes

`--check KEY` judges one image whose ELF has been built; `--population` is the part
that needs no build (every image's source constant is found, once); `--selftest`
drives the frame reader and the rule; `--list` prints the keys.
"""

from __future__ import annotations

import argparse
import re
import shutil
import subprocess
import sys
from dataclasses import dataclass
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]

#: A frame may take at most this fraction of the declared stack.
BUDGET_NUM = 1
BUDGET_DEN = 2

#: An image whose disassembly yields fewer functions with a frame than this is one
#: this reader did not understand, not one with small frames.
MIN_FRAMED_FUNCTIONS = 50

#: The committed worst chain may differ from the one an ELF yields by this much before the gate
#: asks for the figure to be re-committed with its reason. A compiler's inlining moves a chain
#: by a few frames' worth of spill; a change to the code moves it by more.
PEAK_TOLERANCE = 128

#: A function name that is the end of the program (a panic). A chain that runs into one
#: is a path no run takes to its end, so what lies beneath it is not part of the peak.
_COLD = re.compile(
    r"panic|unwrap_failed|expect_failed|rust_begin_unwind|index_fail|slice_(?:start|end)_index"
)

#: The name of the functions an executor calls through a function pointer, one per task type: no
#: `bl` names them, so each is a root of its own, called from the frame of the thread's entry.
POLLED_TASK = "poll_erased"


@dataclass(frozen=True)
class Image:
    key: str
    elf: str | None  # relative to the repository root; None where the build dir is the caller's
    source: str  # the file that declares the task's stack
    pattern: str  # one capture group: the stack, in `unit` bytes
    unit: int
    entry: str  # a substring of the demangled name of the task's entry function
    #: The worst chain of direct calls under the entry, in bytes, as last committed; None where
    #: no figure is committed yet and the gate only reports it.
    peak: int | None = None


IMAGES = (
    Image(
        key="frt",
        elf="deploy/mcu-freertos-demo/target/thumbv7m-none-eabi/release/mcu-freertos-demo",
        source="deploy/mcu-freertos-demo/src/main.rs",
        pattern=r"const WZ_TASK_STACK_WORDS: u16 = (\d+);",
        unit=4,
        entry="mcu_freertos_demo::wz_task",
        # 7,664 bytes over 13 frames, read by Layer Q on one build host at the SCE pin ed2f5d7453:
        # `wz_task` 5,352, then the session's receive path, `dispatch_unit` 76, `read_unit_in` 108,
        # `decide_unit_in` 352, `parse_frame_payload_out_of_line` 1,536 and
        # `refuse_unknown_mandatory_ext` 56, and the frames beneath them. `wz_task` is most of it,
        # because the task's own locals hold the session it drives; its frame read 6,296 at the pin
        # b2ff4da1cb, 5,488 at 11e90bcd77 and 5,352 from dc579571aa on. It is the chain of direct
        # calls, with 6 calls through a register on the path not followed, so it is what a change
        # to the code moves and not a bound on a run.
        #
        # 2026-11-02 -- 7,956 bytes over 13 frames (+292), read by Layer Q on hosted run
        # 41411911409 and on a build host at main's 0796630b67, with 5 calls through a register on
        # the path not followed (6 before). `wz_task` is still 5,352, so the 292 are in the frames
        # beneath it, the session's receive path. Which of the commits to that path since the
        # figure was read moved it (the Frame read in place, `c7afd33520` and `0a522369e2`, or the
        # SCE pin moves of the day) is not separated: the frames of the chain are not printed.
        #
        # 2026-11-06 -- 7,436 bytes over 8 frames (-520), read by Layer Q on hosted run
        # 42061671165 (main's 215e687827) and on this machine at 0d824e8d5c (SCE pin 06f8147241)
        # alike, 5 calls through a register not followed. The receive path through
        # `parse_frame_payload_out_of_line` is no longer the worst chain: the worst is now the
        # handshake's, `wz_task` 5,368, `dispatch_unit` 80, `read_unit_in` 112, `decide_unit_in`
        # 376, `decode_accept_cookie` 784 and `hmac::get_der_key` 352, and two frames beneath.
        # The pin move to 06f8147241 did not move it (the same figure before and after it); which
        # change since 0796630b67 shrank the receive path below this one is not separated, as no
        # hosted Layer Q decided between the two readings.
        #
        # 2026-11-20 -- 7,652 bytes over 9 frames (+216), read by Layer Q on hosted run
        # 44669791897 (main's cd240d4b4) and on a build host at main's e924c1792 alike, 5 calls
        # through a register not followed. The same handshake chain, with one frame more:
        # `SessionLinkActions::admit_open_syn` 320 is now its own frame between `decide_unit_in`
        # (376 -> 256) and `decode_accept_cookie` (784 -> 792). The function grew the fixed-cookie
        # branch and the held answer of that day's commits (`2c1b3d71e`, `bb3967754`,
        # `19e545cd3`), the only ones to touch it since the last reading, and it is no longer
        # inlined into `decide_unit_in`. `wz_task` is 5,376 (+8).
        #
        # 2026-12-01 -- 6,956 bytes over 10 frames (-696), read by Layer Q on a build host at the
        # integration tree int-1201c (main's e359527c85 with the batch of that day), 2 calls
        # through a register on the path not followed (5 before). The same handshake chain under a
        # changed receive: `wz_task` 4,488 (-888), then `UnicastRx::dispatch_datagram` 184,
        # `drive::dispatch_copied` 128, `dispatch_control_in_place` 104 and
        # `read_control_in_place` 392 in place of `dispatch_unit`, `read_unit_in` and
        # `decide_unit_in`, then `admit_open_syn` 320, `decode_accept_cookie` 624,
        # `hmac_key_block` 352 and SHA-256's two frames. The task's frame fell with the receive
        # that lends each record where its datagram lies; the commits that moved it were not
        # separated.
        #
        # 2026-12-11 -- 5,708 bytes over 11 frames (-1,248), read by Layer Q on build host pc6 at
        # `e4e79e1e9a` (main with this figure's two commits, rust 1.100.0), 3 calls through a
        # register on the path not followed: `wz_task` 3,200, `PumpRx::take_held` 128,
        # `StreamFlow::receive` 176, `dispatch_datagram` 192, `control_unit` 120,
        # `dispatch_control_in_place` 80, `read_control_in_place` 576, `decode_accept_cookie` 616,
        # `signing_key::keyed` 256 and SHA-256's two frames. Main read 7,476 before them. Of the
        # growth since the last figure, the pin to rust 1.100.0 (`4ce85799ad`) is 176: 7,292 the
        # tree before it and 7,468 at it, `wz_task` 4,616 -> 4,864 and `admit_open_syn` inlined
        # into `read_control_in_place` (304 + 320 -> 576); the rest is the code before it, the
        # receive that walks the face, which put `take_held` and `StreamFlow::receive` on the
        # chain. Then `b899eea5df` writes a held session's link and kernel in their heap cells,
        # not on the task's frame (`wz_task` 4,864 -> 3,200), and `e4e79e1e9a` hashes a long
        # signing key where it is made, so no MAC hashes one (`hmac_key_block` 352 ->
        # `keyed` 256).
        #
        # 2026-12-13 -- 5,572 bytes over 10 frames (-136), read by Layer Q at main's 588b5c261c
        # and alike at 3c8e26eb8d, a group change on it that moves no frame of the chain, 3 calls
        # through a register on the path not followed. The same handshake chain with one frame
        # fewer: `dispatch_control_in_place` (80) is off it, `StreamFlow::receive` is 176 -> 144,
        # `dispatch_datagram` 192 -> 176 and `control_unit` 120 -> 112. The fall is main's, since
        # the figure above; the commits that moved it were not separated.
        #
        # 2026-12-25 -- 4,920 bytes over 15 frames (-652), read by Layer Q on hosted run 51561790474
        # (main's 404df62b5f), 2 calls through a register on the path not followed (3 before). The
        # check of the accept cookie (`decode_accept_cookie` 616, `signing_key::keyed` 256 and
        # SHA-256's two frames) is no longer on the worst chain, and the task's own frame is 2,888
        # (3,200). The worst is now the read of an OAM's extensions: `wz_task`, `PumpRx::take_held`
        # 152, `StreamFlow::receive` 88, the call of a unit 296, `control_unit` 136,
        # `read_control_in_place` 176, `read_control` 528, the OAM's view 64, the walk of its chain
        # 224, `judge_entry_body` 176 and the reads beneath it. The commits that moved it were not
        # separated.
        #
        # 2026-12-31 -- 4,512 bytes over 14 frames (-408), read by Layer Q at the integration tree
        # 50d6396, 2 calls through a register on the path not followed. The same read of an OAM's
        # extensions with a shorter way to it: `wz_task` 2,992 (2,888) calls `no_unit` 40 and
        # `control_unit` 160 (136), and `PumpRx::take_held` 152, `StreamFlow::receive` 88 and the call
        # of a unit 296 are off it; the chain's walk is 160 (224). The commits that moved it were not
        # separated.
        peak=4512,
    ),
    Image(
        key="frt2",
        elf=(
            "deploy/mcu-freertos-demo/target-two-session/thumbv7m-none-eabi/release/"
            "mcu-freertos-two-session"
        ),
        source="deploy/mcu-freertos-demo/src/two_session/main.rs",
        pattern=r"const WZ_TASK_STACK_WORDS: u16 = (\d+);",
        unit=4,
        entry="wz_task",
        # 4,012 bytes over 8 frames, read by Layer Q on one build host at the SCE pin ed2f5d7453
        # (the same at 11e90bcd77): `wz_task` 632, the scenario's `client_put_reaches_the_router`
        # 456, the session's send 920, `push_body` 844, `try_as_borrowed` 960 and the borrow of the
        # Put 112. It is the chain of direct calls, with 15 calls through a register on the path
        # not followed (the pump and the executor's polled tasks), so it is what a change to the
        # code moves and not a bound on a run: the qemu run of the same image reads a stack peak
        # of 8,968 of 32,768 bytes. Before the group session was spawned from a seed
        # (`MulticastSeed`) the worst frame of the image was `TwoSessions::spawn` at 16,208 and
        # the chain 17,820; the figure here is what is left of them. 2,360 bytes over 8 frames at the
        # SCE pin 9619440966 (4,012 before it), read by Layer Q on one build host on main's
        # d7dc86a826 and on a tree that adds only a zero-sized field, with the same chain: the
        # frames are `wz_task` 632, `TwoSessions::spawn` 744, the session's send 792 and three
        # small ones beneath it; `push_body` and `try_as_borrowed` (1,804 bytes together) are no
        # longer on it. The chain moved with the pins since ed2f5d7453 (main's own code did not
        # change it), and the share of each pin, and whether the two functions were inlined or
        # shrank, are not separated.
        #
        # 2,512 bytes over 8 frames on hosted run 43914611055 (`65ec9acd16`) and on pc2 at that
        # head, the same chain: `wz_task` 704 (632), `TwoSessions::spawn` 792 (744), the session's
        # send 824 (792) and the small frames beneath it. The group session's parameters gained
        # the preset's Join rule and `max_sessions` (2026-11-14), and the image did not build
        # again until it named them (`681bf449a1`): at `4ef678910d` it stops at `MulticastParams`,
        # so the window has no reading of its own between the two figures, and the 152 bytes are
        # those three frames, which build and spawn the group session and send on it.
        #
        # 2026-12-01 -- 6,860 bytes over 12 frames (+4,348), read by Layer Q on a build host at the
        # integration tree int-1201c (main's e359527c85 with the batch of that day), 10 calls
        # through a register on the path not followed. A new worst chain, not a grown one: the
        # group session's receive under the executor's poll of its task, which the chain of direct
        # calls now reaches from the entry: `wz_task` 1,856, the poll of
        # `multicast_session_task_seeded` 3,504 (the image's largest frame), the group's record
        # walk, `network_message::walk_records` 64, `lend_body::<PushBody>` 224, `read_push`
        # 456, `MsgPutView::read_with` 232 and the walk of the Put's extension chain down to
        # `read_vle_inner`. The image is the same code whatever its run reaches: this figure is
        # the static chain, which the test's lent records (`29b0b0c5ad`) do not move. The commits
        # that put the group task's poll on a path of direct calls (the group's driver held by one
        # owner in its own row, the lent group records) were not separated.
        #
        # 2026-12-11 -- 6,080 bytes over 10 frames (-780), read by Layer Q on build host pc6 at
        # `3e635bdb5a` (main's e4e79e1e9a with this branch, rust 1.100.0), 2 calls through a
        # register on the path not followed. The same Layer Q read 7,036 over 14 frames at
        # `dacfbcc9a6`, the tree before `fddcc46738`: the group task's receive chain above, with
        # the poll of `multicast_session_task_seeded` at 3,608. `fddcc46738` reads a group
        # datagram where the socket's queue holds it, as the unicast link does, where the task's
        # step had copied the 1,548-byte slot to its stack twice; that poll's frame is 832 now
        # and its chain is no longer the worst. The worst is now the group session's spawn:
        # `wz_task` 1,784, `TwoSessions::spawn` 2,080, `spawn_multicast_session_seeded` 2,048,
        # four drop glues of 16 (the group task's future, its transport and its socket, dropped
        # when the spawn does not take them), `vPortFree` 24, `xTaskResumeAll` 40 and
        # `xTaskIncrementTick` 40. The image's largest frame is `wz_link_lwip::recv_thunk` 3,112.
        #
        # 2027-01-01 -- 5,944 bytes over the same 10 frames (-136), read by Layer Q at `cc2f6366fc`
        # (rust 1.100.0), 1 call through a register on the path not followed: `wz_task` 1,720 and
        # `TwoSessions::spawn` 1,912 give back 232, `spawn_multicast_session_seeded` takes 96 of
        # it at 2,144, and the rest of the path is as it was. The commits were not separated.
        peak=5944,
    ),
    # The Zephyr node on the fixed-memory profile: its main thread's stack is the overlay's
    # `CONFIG_MAIN_STACK_SIZE`, and the image is built by west into a directory Layer Qzb
    # owns, so the caller names the ELF and the objdump of the SDK that linked it.
    # The node's loop (`fixed_node::run`) is inlined into `start`, the function the board's
    # `wz_app_main` calls, so `start` is the frame the loop's own locals lie in (4,680 bytes
    # in the image of 2026-10-22). It was a function of its own once, and the gate named it
    # then; a name that has no frame is a gate that judged nothing, which it now says.
    #
    # Since the peer tables went to a static (round 3618) the hosted image names no frame for
    # `start`: the three hosted images before it read 4,664 bytes for it, the three after it
    # none (runs of 2026-10-25, 05:13 UTC and 06:35 UTC). What it held was the tables, which are
    # not on the stack now, so what is left of it is inlined into `wz_app_main`, the thread's
    # entry symbol, as the client's `run` is. The entry is that symbol, which is the frame the
    # loop's own locals lie in whichever way `start` is compiled.
    #
    # `peak` is 13,624 bytes over 12 frames, read from the image of the datagram row (the node of
    # `fixed_node.rs`, `overlays/t2g_fixed.conf` with both pools) built for the T2G board at tree
    # ff6a235d9d: `wz_app_main` 40, the node's `start` 6,296 (the largest frame of the image; the
    # session table, the dialer and the application layer are built in it as values), the connect
    # manager's three frames (552, 264 and 176) and the slot dialer's `open` path, 4,952 in its
    # first frame, with 16 calls through a register on the path not followed. It was 13,608 at the
    # tree of the same morning before the engine's lent response became a view (the connect
    # manager's first frame 544 and `start` 6,288 then), so the figure follows the code within
    # a few frames' worth and the tolerance is the gate's. The chain is not a bound on this image:
    # the kit's own reading is 13,736 bytes (scripts/kit-lane.sh run zephyr-fixed, the stack line of
    # HW.7 in 3 of 3 runs), 112 over the chain, which the 16 calls through a register not followed
    # account for, so the resource budget's row carries `chain_misses`.
    #
    # 13,376 bytes over 12 frames on hosted run 43914611055 (`65ec9acd16`) and on pc2 at that
    # head, the same chain: `start` 6,160, the connect manager's 544, 272 and 176, the dialer's
    # `open` path 4,840. pc2 reads 13,408 at `4ef678910d` (`start` 6,176, the dialer 4,848), so the
    # 216 bytes the chain fell since ff6a235d9d are the commits of 2026-11-05 to 2026-11-16 (they
    # were not bisected: no hosted run reached Qzb between them) and 32 the handshake held to
    # `open_timeout` alone, which the dial path is. The kit's reading was not taken again.
    #
    # 13,512 bytes over 15 frames on hosted run 44740160167 (`581714684`): the same head to the
    # dialer's `dial_expecting` 4,840, then the slot claim 464, `LwipUdpDriver::new` 280 (the
    # lwIP driver U3's step L6b removed; the slot's link is the engine's `LinkBody` since, written
    # where it is kept by `IpStack::datagram_link_in`),
    # `note_endpoints` 416 and the end's locator text (`Locator::text` 128, `push_ipv4` 40,
    # `push_u64` 64 and the u64 division 88). 3dd108842 names a link's ends by the engine's locator
    # rule instead of `write!` into fixed text: `core::fmt` writes through a register, which the
    # reader does not follow, and the rule's text writer is direct calls, so the chain now reaches
    # a path it could not see before. The kit's reading was not taken again.
    #
    # 12,616 bytes over the same 15 frames on hosted run 44895098050 (`c72460b30`) and on a build
    # host at the runtime-config 4b integration tree: `start` is 5,584, and the rest of the chain
    # is the frames above. The commits between `581714684` and `c72460b30` were not bisected (no
    # hosted run reached Qzb between them). The kit's reading was not taken again.
    #
    # 11,352 bytes over 9 frames on 2026-12-01 (a local kit-lane build): `start` 5,640, the
    # connect manager's 360, 240 and 40, the dialer's `dial_expecting` 216, `spawn_session` 4,720
    # and the copy under it (16 and 80). Its parent tree read 16,032 over 10 frames: `spawn_session`
    # built the session's layer on its own frame and then again in `spawn_pump`'s, which moved it
    # into the task's future (3960d12ae0). The layer is now made inside the future (`spawn_pump_with`,
    # in wz-runtime-coop), so `spawn_pump` left the chain. The kit's reading was not taken again.
    Image(
        key="zephyr-fixed",
        elf=None,
        source="deploy/zephyr-admin-node/overlays/t2g_fixed.conf",
        pattern=r"(?m)^CONFIG_MAIN_STACK_SIZE=(\d+)\s*$",
        unit=1,
        entry="wz_app_main",
        peak=10304,
    ),
    # The same node over `tcp/` (`overlays/t2g_tcp.conf` after `overlays/t2g_fixed.conf`, the node of
    # `fixed_tcp.rs`): the stack is the fixed-memory overlay's, which the TCP overlay does not state
    # again, and the chain is its own. `peak` is 13,184 bytes over 6 frames, read at tree ff6a235d9d:
    # `wz_app_main` 3,664 (the thread's entry, with the loop's set-up inlined), `fixed_tcp::start`
    # 6,408, `install_observer` 1,904, `canonize_keyexpr_as` 1,112 and the two copies under it (16
    # and 80), with 5 calls through a register not followed. The worst chain here is the observer's
    # install and not the dial path the datagram node's is. The row exists so that each image is
    # held to its own figure: one key for both held neither, since this chain sits 440 bytes under
    # the datagram node's and the two move apart with each change. The kit's own reading is 13,240
    # bytes (scripts/kit-lane.sh run zephyr-fixed-tcp, the stack line of HW.7 in 3 of 3 runs), 56
    # over the chain, which the 5 calls through a register not followed account for, so the resource
    # budget's row carries `chain_misses`.
    #
    # 13,416 bytes over the same 6 frames on hosted run 43914611055 (`65ec9acd16`) and on pc2 at
    # that head: `wz_app_main` 3,896 (3,664), `fixed_tcp::start` 6,416 (6,408), `install_observer`
    # 1,896, `canonize_keyexpr_as` 1,112 and the two copies. pc2 reads 13,456 at `4ef678910d`
    # (`start` 6,456), so the 232 bytes of the thread's entry are the commits of 2026-11-05 to
    # 2026-11-16 (not bisected: no hosted run reached Qzb between them) and the 40 `start` gave
    # back are this window's. The chain is now over the kit's reading of 2026-11-05 (13,240),
    # which was not taken again, so the resource budget's row no longer carries `chain_misses`.
    #
    # 12,032 bytes over the same 6 frames on hosted run 44895098050 (`c72460b30`) and on a build
    # host at the runtime-config 4b integration tree: `wz_app_main` 3,872, `fixed_tcp::start` 5,056
    # (6,416), the observer's install and the canonizer as before. The commits since `65ec9acd16`
    # were not bisected. The chain is under the kit's reading of 2026-11-05 (13,240) again, so the
    # resource budget's row carries `chain_misses` again.
    #
    # 12,520 bytes over 7 frames on 2026-12-01 (a local kit-lane build, at main f0c4f4d77f and with
    # the layer made inside the pump's future): `wz_app_main` 3,632, `fixed_tcp::start` 5,160,
    # `install_observer` 3,224 (1,896), the canonizer 368 (1,112) and its walk (112, 16 and 8). The
    # observer's install grew with the observer's tables lent at open and kept as rows of one table
    # (the commits since `c72460b30`, not bisected), and the canonizer fell with its walk in one
    # pass. The chain is still under the kit's reading of 2026-11-05, so `chain_misses` stays.
    #
    # 11,704 bytes over 7 frames on 2026-12-05 (Layer Qzb on a build host, main of 2026-12-05 with
    # the fixed client given its dial): `wz_app_main` 2,728 (3,632), `fixed_tcp::start` 5,128,
    # `install_observer` 3,336, the canonizer 376 and its walk (112, 16 and 8). The thread's entry
    # gave back 904 bytes (the commits since `f0c4f4d77f`, not bisected). `zephyr-fixed` read
    # 10,304 over 8 frames at the same tree (`wz_app_main` 4,640, the connect manager's 360, 240
    # and 40, `dial_expecting` 208, `spawn_session` 4,720, the copy 16 and 80), from 11,352.
    #
    # 11,160 bytes over the same 7 frames on 2026-12-10 (the kit lane's build and Layer Qzb at
    # main 6f3cf01b2a read alike): `install_observer` 3,336 to 2,792 and every other frame as
    # before. The observer's tables changed under it since 2026-12-05 (the numbering of
    # subscribers and queryables from one source, the drained mark dropped; not bisected).
    Image(
        key="zephyr-fixed-tcp",
        elf=None,
        source="deploy/zephyr-admin-node/overlays/t2g_fixed.conf",
        pattern=r"(?m)^CONFIG_MAIN_STACK_SIZE=(\d+)\s*$",
        unit=1,
        entry="wz_app_main",
        peak=11160,
    ),
    # The Zephyr CLIENT on the fixed-memory profile: the same rule, over the overlay of its own.
    # Its `run` is inlined into the board's `wz_app_main`, which is the thread's entry symbol.
    #
    # `peak` is the worst chain of direct calls the reader follows (the handshake path:
    # `wz_app_main`, the polled pump task, `dispatch_copied`, the observer's drain and
    # `dispatch_network_message_at`), read from the image of 2026-10-23 whose node is
    # `wz_session_mcu::slot_node`, shared with the host node: 6,904 bytes, 64 more than the
    # image of the same tree with the node written in `fixed_client.rs` (6,840), all of it in
    # `wz_app_main`'s own frame (1,552 against 1,488). The kit's own reading of that image over a
    # dial, a handshake and 4000 answered queries is 6,000 bytes of the main stack, so the chain
    # is above what a run reaches: it counts a call no run makes in that order. It is the figure a
    # change to the code moves, and is held for that.
    #
    # 7,128 bytes in the hosted image of 2026-10-25 (10 frames, 13 calls through a register not
    # followed), 224 above the figure above: 208 of it is `wz_app_main`'s own frame (1,760 against
    # 1,552), which holds the whole node's construction because `run` is inlined into it, and 16 is
    # the frames beneath. What the node's construction gained since is the declared node's entities
    # (a subscription's answer from a cell, the liveliness tokens), the listening acceptor and the
    # group plane, each a value `ClientNode` holds and `run` takes apart; the two this image has
    # (`Listening::NONE` and `NoPlane`) are zero-sized, so the growth is the code around them and
    # not their storage. Read off the failing run's own report, not derived: the first run to show
    # 7,064 (frame 1,688) is the one before the listener and the plane landed, and the commits in
    # between are not separated further than that.
    #
    # 7,540 bytes in the hosted image of run 40180823025 (head 4b60f87e5, 15 frames, 10 calls
    # through a register not followed), 412 above the figure above. The worst chain is no longer
    # the handshake path: it runs through the connect manager, which the node ticks from
    # `wz_app_main` (1,856): `ConnectManager::tick` 1,824, two frames of its own beneath it (392
    # and 120), `SlotDialer::dial` 1,216, the pump's `PumpSlots` 64 and what is under it. The
    # manager holds its peers by the shared planner since round 3613, and by a 17-byte key since
    # round 3629 (it was a 64-byte endpoint text in every table, action and sort, and the chain
    # read 8,900 then, in the hosted image of 2026-10-25 07:21 UTC). It is 1,676 bytes under the
    # stack. Read off the failing run's own report, not derived.
    #
    # 7,280 bytes in the hosted image of run 40197999107 (head 4d9543fcb, 10 frames, 9 calls
    # through a register not followed), 260 BELOW the figure above. The same job read 7,644 over 15
    # frames at the head of run 40187337746 (5fe6b421c), so the chain moves by a few hundred bytes
    # between trees that change nothing this node's loop calls: it is the frames of the manager's
    # tick, `SlotDialer::dial` and the pump (1,200 to 1,900 bytes each) as the compiler inlines
    # them. The tolerance of 128 is smaller than that spread, so the row follows what the hosted
    # run reads and not what a change should have caused; the cause of the fall from 15 frames to
    # 10 was not separated.
    #
    # 6,940 bytes in the bench host's build of 2026-10-27 over 15 frames, which is what the hosted
    # image reads for the same tree: the host read 7,152 where the hosted job read 7,296 before the
    # console line's buffer left `wz_app_main` (-144), the two were equal at that tree. The
    # not-a-Frame dispatch of `wz-session-core` is three steps now (`decode_unit_in`,
    # `decide_unit_in`, then the engine's event in `dispatch_unit_in`), so the 720-byte decoded
    # message is the only copy held across them, and the worst chain is no longer the engine's
    # answer to a handshake under that dispatch (2,432 bytes of frame) but the connect manager's
    # dial path: `wz_app_main` 1,784, `ConnectManager::reconcile` 1,280 and two frames of its own
    # (416, 112), `SlotDialer::dial_expecting` 1,216, the pump's `PumpSlots` 64.
    #
    # 6,372 bytes after the SCE pin moved to `6dbfa6a521` (576 less, the bench host's build, 15
    # frames, 10 calls through a register not followed). The engine's microstep buffers are sized
    # to each document's state tree there, which took `decide_unit_in` from 3,024 to 936 bytes, and
    # the worst chain is still the dial path, now through the pump into the engine's open step:
    # `wz_app_main` 1,784, `ConnectManager::reconcile` 1,280 with its two frames (416, 112),
    # `SlotDialer::dial_expecting` 1,216, `PumpSlots` 64, `SessionPump` 216, four engine frames
    # (40, 56, 40, 112), `enter_entry_set` 40, `SessionActionsBinding` 544 and the initial-SN hash
    # (`Shake128::absorb` 20, `keccak::f1600` 432).
    #
    # `peak` is 5,896 bytes with `CONFIG_WZ_INITIAL_SN_COMPACT` (the fixed overlay turns it on):
    # the initial-SN hash is a function of no frame of its own, so the two frames above are not
    # on the chain, 476 bytes less, at 17 frames and 12 calls through a register not followed.
    # The kit's reading did not move (5,904 in the resource budget's row).
    #
    # `peak` is 5,512 bytes once the connect manager's `drive` and `ask` take the planner's call as a
    # trait object: each of the manager's thirteen calls had its own copy of both, and the main frame
    # that held them fell from 1,792 to 1,256 bytes (the manager's frame 1,280 to 1,056, and the one
    # under it 416 to 800, the loop of `drive` now being its own frame). The kit's reading did not
    # move, so it is 392 bytes over the chain: the row carries `chain_misses`.
    #
    # `peak` is 5,480 bytes with the session's link driver named by its type
    # (`SessionRuntime::Driver`): the calls the session makes through the link are direct calls,
    # 3 fewer through a register on the path (9), and 32 bytes less. The kit's reading did not move
    # (5,904), so it is 424 bytes over the chain. The 5,512 before was not a bound either: the
    # connect manager's trait object had put a register call in `ask`, which hid its callee's
    # frame from this reader, so part of the fall to it was a call this reader cannot follow.
    #
    # `peak` is 4,980 bytes once the dial hands the slot the function that makes the session's
    # parameters, and no longer the parameters: they were copied into the frame of each call they
    # passed through (328 bytes), and `dial_expecting` fell from 1,224 to 688 bytes. The slot's
    # `open` is a frame of 856 bytes beneath it, which holds them while the bundle is built. The
    # kit's reading did not move, 5,904, so it is 924 bytes over the chain: the path that sets it
    # is not this one (the bound, 6,084, follows the calls through a register).
    #
    # `peak` is 4,172 bytes once the connect manager's actions are one buffer that `drive` fills
    # through `ask` and `take` reads in place (`drive` 800 to 536 bytes, `ask` gone from the chain)
    # and `reconcile` puts the rows in the list's order in place (it held two copies of the table,
    # and left the chain). The worst chain is now the receive's: `poll_erased`,
    # `dispatch_datagram_unit`, `dispatch_copied`, `dispatch_unit_borrowed` (756), `decode_unit_in`
    # under the main frame, 13 frames and 3 calls through a register. The kit's reading is 4,280,
    # 108 over the chain (it was 5,248 while the dial and the planner were the worst paths).
    #
    # `peak` is 3,620 bytes once the loop's node, factory and host are built in the storage's arena
    # (`NodeStorage::run`, 576 bytes of `.bss`) and not held as locals of the main function, which
    # is 704 bytes of frame and was 1,256: they were under every call the loop makes. The same
    # receive chain, 13 frames; the kit's reading is 3,728, 108 over.
    #
    # `peak` is 3,564 bytes once the receive decodes a transport message into a slot its caller
    # lends and no frame between the parser and the judgement holds a copy of it: `parse_init`
    # (1,008 bytes, a local frame of 712 beside the caller's) is no longer the deepest path, and
    # the dial is: `wz_app_main` 704, `reconcile` 456, `drive` 536, `dial_peer` 112,
    # `dial_expecting` 688, the slot's `open` 856, `ext_chain_of` 212, 7 frames and 7 calls through
    # a register. The kit's reading is 3,640, 76 over.
    #
    # `peak` is 3,192 bytes once the dial's link is made in the slot's claim (`claim_with`: the
    # 176-byte driver is no longer a copy in `dial_expecting`'s frame) and the receive's records are
    # decoded in the binding that lends them (`lend_declare` 2,064 bytes and `lend_push` 1,776 were
    # a default, the decode's return value and the unwrapped copy of the largest message a record
    # can be; the generated `decode_into` writes it once): the largest frame is now the eager
    # `Response` record, 1,280 bytes, and the chain is 12 frames.
    #
    # `peak` is 3,132 bytes once the peer table builds an entry in its row (`PeerEntry::init_in`;
    # the planner's `open` was 1,008 bytes of frame, the machine's kilobyte as a temporary) and the
    # key matcher's view of a key is one array on this profile: the dial is the longest direct
    # chain, 7 frames: `wz_app_main` 704, `reconcile` 456, `drive` 536, `dial_peer` 112,
    # `dial_expecting` 256, the slot's `open` 856, `ext_chain_of` 212, and 9 calls through a
    # register on the path. The kit's reading was 3,208, 76 over.
    #
    # `peak` is 3,088 bytes once the session's bundle is written in its slot field by field
    # (`SessionLinkActions::build_in`, the four handshake ext chains each written by a function of
    # its own): the slot's `open`, `init_core` and the chain writer are about 570 bytes where
    # `open` and `ext_chain_of` were 1,068, and the longest direct chain is the handshake's parse
    # now, 13 frames: `wz_app_main` 704, the executor's poll 112, `dispatch_datagram_unit` 168,
    # `dispatch_copied` 80, `dispatch_unit_borrowed` 768 (it holds the 720-byte inbound frame),
    # `decode_unit_in` 320, `parse_unit_into` 56, `parse_init` 432, `decode_handshake_ext_chain_into`
    # 304 and the codec's four, 3 calls through a register. The kit's reading is 3,192, 104 over; the
    # first tick, which dials, reads 3,048.
    #
    # `peak` is 3,024 bytes once a received handshake message keeps the entries of the extensions the
    # build reads and the header of every entry (`ReceivedExtChain`, in place of eight entries of 65
    # bytes: the inbound frame the decoder is lent is some 330 bytes smaller), and the dial is the
    # longest chain again, 16 frames: `wz_app_main` 704, `reconcile` 456, `drive` 536, `dial_peer`
    # 112, `dial_expecting` 256, the session pump's `build_in` 216, the engine's five frames
    # (`run_main_event_loop` to `enter_entry_set`) 288, `send_open_syn` 304, `emit_on_link` 64 and
    # the 64-bit division 88, 9 calls through a register. The kit's reading was 3,048, 24 over.
    #
    # `peak` is 2,812 bytes once the connect manager's actions are a field of the manager (they
    # were 248 bytes of `drive`'s frame; the manager is in the node's storage) and a new row is
    # built in the table's row (`push_with`; `reconcile` held the 152-byte row twice): the dial is
    # off the longest chain, which is the key matching under a query's answer now, 12 frames:
    # `wz_app_main` 704, the executor's poll 112, `dispatch_datagram_unit` 168, `dispatch_copied`
    # 80, the session events 28, `dispatch_event_among` 576, `keyexpr_intersects_text` 552,
    # `keyexpr_intersects_target` 560 and three small ones, 4 calls through a register. The kit's
    # reading is 2,888, 76 over.
    #
    # `peak` is 2,784 bytes once the key matcher's view of a key is not built before it is used
    # (`KeyChunks` keeps its 32 slots uninitialised, and `keyexpr_intersects_target` no longer holds
    # a second copy of the view, 256 bytes): the longest chain is the same path, 13 frames, and the
    # bound (3,816, 4,016 and 4,744 on the three images) is a query's reply through the network
    # stack's send. The kit's reading is unchanged, 2,888.
    #
    # `peak` is 2,616 bytes once the node's set-up and its loop are two functions (`start` in the
    # image's own `fixed_client.rs`, over `ClientNode::start`, whose frame is gone before the first
    # round, and `RunningNode::drive`, the loop): the main function is 176 bytes where it held the
    # whole set-up as values (704), the loop under it is 400, and the dial is the longest chain
    # again, 17 frames: `wz_app_main` 176, `drive` 400, `reconcile` 448, the manager's `drive` 264,
    # `dial_peer` 112, `dial_expecting` 256, the pump's `build_in` 216, the engine's five frames
    # 288, `send_open_syn` 304, `emit_on_link` 64 and the 64-bit division 88, 12 calls through a
    # register. The kit's reading is 2,696, 80 over.
    #
    # `peak` is 2,560 bytes once the runtime takes no interrupt lock (`CONFIG_WZ_SINGLE_CONTEXT`,
    # which this image's overlay turns on): 56 bytes less over the same 17 frames. The kit's reading
    # is 2,672, 112 over.
    #
    # `peak` is 2,740 bytes with the engine's Appendix D linked once for the program (SCE pin
    # b1ede72108): the worst chain of direct calls is 14 frames with 41 calls through a register on
    # the path not followed, where it was 17 frames. The frames of the engine's procedures
    # are frames of their own now (`Engine::run_main_event_loop` 188, the turn's 40, `take_event`
    # 16, `take_microstep` 232, `enter_states` 232), where the engine of each machine was five
    # frames of 288 bytes in all. The kit's reading is 3,000, 260 over.
    #
    # `peak` is 2,536 bytes at SCE pin f167223931 (packed rows, the engine taking events as numbers,
    # the engine's constructor and exit walk out of line): the worst chain is 13 frames, the dial's
    # `build_in` is 80 bytes where it was 600, and `take_microstep` is 120 where it was 232. The
    # kit's reading is 2,912, 376 over.
    #
    # `peak` is 2,416 bytes once the connect manager's `reconcile` puts the rows in order by swaps
    # of neighbours and not by `rotate_right(1)` (the library's rotation held a row and a buffer of
    # its own in the frame: 448 bytes of frame, 328 now). The kit's reading is 2,720, 304 over: it
    # is the handshake's parse now, the receive of an Init (`read_unit_in`, `decode_unit_in`,
    # `parse_init`), where it was the engine's answer to the message under a decoded-message slot
    # that nothing read any more.
    #
    # `peak` is 2,424 bytes at SCE pin 98803c0bc8 (ADR 0075), 8 more: the gate had held the 2,416
    # inside its tolerance, and the figure follows the image now. Which frame grew was not
    # attributed; the kit's reading, 2,720, did not move.
    Image(
        key="zephyr-client-fixed",
        elf=None,
        source="deploy/zephyr-admin-node/overlays/t2g_client_fixed.conf",
        pattern=r"(?m)^CONFIG_MAIN_STACK_SIZE=(\d+)\s*$",
        unit=1,
        entry="wz_app_main",
        # 2,648 bytes over 10 frames at the SCE pin 9619440966 (2,424 before it): the pin regenerated
        # the codecs, and the receive path's frames grew by 224. The same figure for the heap and the
        # batching clients. 2,656 once the reader counts the word a function allocates with `str.w rN,
        # [sp, #-4]!` (two on this chain).
        #
        # 2,376 bytes over 13 frames at the SCE pin 0907db47a2 with the Response read as its view and
        # the writer of a response in the parts form: the chain of direct calls is now the receive
        # path into the engine's turn and the session's send, the same for the heap and the batching
        # clients.
        #
        # 2,680 bytes over 14 frames on hosted run 43914611055 (`65ec9acd16`) and on pc2 at that
        # head, and the worst chain is the dial again: `wz_app_main` 176, the running node 400, the
        # connect manager's 328, 264 and 112, the dialer's `dial_expecting` 200, the slot's claim
        # 624, the link noting its endpoints 280 and the locator written as text (104, then the
        # digits' 40, 64 and the division's 88). At `4ef678910d` the image did not build (its run
        # arena was smaller than the host, factory and node) until the dialled handshake was held to
        # `open_timeout` alone and its two per-phase limits retired, so which commit since
        # 2026-11-05 made the dial the longest path was not bisected. The heap and batching rows are
        # read by the kit lane only and keep the figure of their last reading.
        #
        # 2,672 bytes on 2026-11-18, once `ZephyrUdpSocket::send_to` wrote the stack's form of
        # the address in place (deploy/resource_budget.json's row says the rest). Layer Qzk had not
        # run on hosted since `ef49dc9911` (2,376 then; the layers before it stopped every run), so
        # the heap, batching, GET and secure rows below were read again on this tree as well.
        # 2,664 on 2026-11-19, read alike on origin 07a955b26 and on the tree that generates the
        # keyexpr relations from SCXML: the six rows below were 8 bytes under (over, for the admin
        # node) their figures before that tree, so it did not move them.
        # 2,280 bytes on 2026-11-21, read by Layer Qzk on a build host at the tree
        # that recovers the kit's text (which frame fell was not attributed).
        # 2,248 bytes over 17 frames on 2026-11-30, read by Layer Qzk on a build host at c36fb81320:
        # the loop's round out of line (`RunningNode::round`), the node driven where `start` put
        # it (`wz_app_main` holds one copy of it, 80 bytes fewer).
        # 1,936 bytes over 11 frames on 2026-12-10, read by scripts/kit-lane.sh build at
        # 08dedf8e16: the dial again, now under the session's open (`open` 616, `init_core` and
        # its `memset`). The path of 2,560 through `ends_fit` and the endpoint text's writers
        # is gone: a socket without IPv6 has its ends answered without writing them (8bed594f5f).
        peak=1936,
    ),
    # The fixed client with its storage block taken from the kernel heap at start
    # (`overlays/t2g_client_heap.conf`, CONFIG_WZ_STORAGE_HEAP, feature `heap-storage`): the code of
    # the fixed client, the slot profile's, with `node_storage` calling the allocator once, in the
    # image's `start`, whose frame is gone before the first round. The longest chain is the fixed
    # client's, so the figure is the same; its stack is the overlay's own, the same bytes.
    Image(
        key="zephyr-client-heap",
        elf=None,
        source="deploy/zephyr-admin-node/overlays/t2g_client_heap.conf",
        pattern=r"(?m)^CONFIG_MAIN_STACK_SIZE=(\d+)\s*$",
        unit=1,
        entry="wz_app_main",
        # 2,664 on 2026-11-19, the fixed client's chain (see its row).
        # 2,280 bytes on 2026-11-21, read by Layer Qzk on a build host at the tree
        # that recovers the kit's text (which frame fell was not attributed).
        # 2,248 bytes over 17 frames on 2026-11-30, read by Layer Qzk on a build host at c36fb81320:
        # the loop's round out of line (`RunningNode::round`), the node driven where `start` put
        # it (`wz_app_main` holds one copy of it, 80 bytes fewer).
        # 1,936 bytes over 11 frames on 2026-12-10, read by scripts/kit-lane.sh build at
        # 08dedf8e16: the dial again, now under the session's open (`open` 616, `init_core` and
        # its `memset`). The path of 2,560 through `ends_fit` and the endpoint text's writers
        # is gone: a socket without IPv6 has its ends answered without writing them (8bed594f5f).
        peak=1936,
    ),
    # The same client with the session coalescing a send window into one datagram
    # (`overlays/t2g_client_batching.conf`). The batch writer and its flush path are two more
    # frames under the observer's drain, which the overlay says: 7,204 bytes in the image of
    # 2026-10-23 on the shared node, against 6,904 for the client without them (and 7,140 with
    # the node written in `fixed_client.rs`). Its stack is the overlay's own.
    #
    # `peak` is 6,940 bytes in the image of 2026-10-27 after the not-a-Frame dispatch was split
    # into three steps (the kit lane's build, 2 runs of the same kit reading, 6,060 bytes), against
    # 7,460 before the split, the same chain as the client without batching: the worst chain is
    # the connect manager's dial path (see the fixed client's row). The 7,460 had been read since
    # 2026-10-23: the slot node keeps the latest sample of a subscription (+136) and holds
    # sessions a peer opened beside the dialled ones (+64), the connect manager is held by the
    # shared planner and by nodes' zids (+88), a few smaller steps, and the log lines are not
    # inlined into the main frame (-144).
    #
    # 6,372 bytes after the SCE pin moved to `6dbfa6a521`, the same chain as the client without
    # batching (see the fixed client's row); the kit's reading, 5,904 bytes, is 24 over that
    # client's.
    #
    # 5,480 bytes with the session's link driver named by its type: the same chain as the client
    # without batching (see the fixed client's row), 40 less than the 5,520 before.
    #
    # 5,004 bytes with the dial handing the slot the function that makes the session's parameters
    # (see the fixed client's row): 476 less, the slot's `open` 880 bytes here.
    #
    # 4,172 bytes with the connect manager's actions as one buffer and its rows reordered in place
    # (see the fixed client's row): the same chain as the client without batching; the kit's
    # reading is 4,280.
    #
    # 3,620 bytes with the loop's node, factory and host built in the storage's arena (see the
    # fixed client's row): the same chain as the client without batching.
    #
    # 2,560 bytes with the runtime taking no interrupt lock (see the fixed client's row): the same
    # chain as the client without batching.
    #
    # 2,740 bytes with the engine's Appendix D linked once for the program (see the fixed client's
    # row): the same chain as the client without batching.
    #
    # 2,536 bytes at SCE pin f167223931 (see the fixed client's row): the same chain as the client
    # without batching.
    #
    # 2,416 bytes with `reconcile` ordering the rows by swaps (see the fixed client's row): the same
    # chain as the client without batching.
    Image(
        key="zephyr-client-fixed-batching",
        elf=None,
        source="deploy/zephyr-admin-node/overlays/t2g_client_batching.conf",
        pattern=r"(?m)^CONFIG_MAIN_STACK_SIZE=(\d+)\s*$",
        unit=1,
        entry="wz_app_main",
        # 2,664 on 2026-11-19, the fixed client's chain (see its row).
        # 2,280 bytes on 2026-11-21, read by Layer Qzk on a build host at the tree
        # that recovers the kit's text (which frame fell was not attributed).
        # 2,248 bytes over 17 frames on 2026-11-30, read by Layer Qzk on a build host at c36fb81320:
        # the loop's round out of line (`RunningNode::round`), the node driven where `start` put
        # it (`wz_app_main` holds one copy of it, 80 bytes fewer).
        # 1,984 bytes over 11 frames on 2026-12-10, read by scripts/kit-lane.sh build at
        # 08dedf8e16: the dial again, now under the session's open (`open` 616, `init_core` and
        # its `memset`). The path of 2,560 through `ends_fit` and the endpoint text's writers
        # is gone: a socket without IPv6 has its ends answered without writing them (8bed594f5f).
        peak=1984,
    ),
    # The fixed client that ASKS (`overlays/t2g_client_get.conf`): the getter of
    # `wz_session_mcu::slot_getter` is the application layer the observer's drain runs inside, and
    # its query path (`get`, the request written into the slot the link lends) is under that drain
    # too. Its stack is the overlay's own.
    #
    # `peak` is 7,092 bytes in the image of 2026-10-27 after the not-a-Frame dispatch was split
    # into three steps (one query in flight; it was 7,784 before the split and 7,672 on
    # 2026-10-23, and 8,588 with four then, whose worst path is another and which was not
    # re-measured). It is now ABOVE what the kit's own reading of the same image reaches over
    # 2,050 answered queries, 6,648 bytes (it was 8,328 before the split and 8,144 on 2026-10-23,
    # when the reading was over the chain): the reply sink the getter hands the session is still
    # called through a register (`ReplySink::on_reply`/`on_final`, which write the plan) and the
    # reader does not follow it, but the path under that dispatch is the engine's answer to a
    # handshake no longer, and the worst chain is the connect manager's dial path (see the fixed
    # client's row). The resource budget's row for this image no longer carries `chain_misses`:
    # the chain is a bound again, for as long as the reading stays under it.
    #
    # 6,524 bytes after the SCE pin moved to `6dbfa6a521` (568 less, 15 frames, 10 calls through a
    # register not followed), the fixed client's chain with the getter's larger main frame (1,856
    # against 1,784) and `dial_expecting` at 1,296 (1,216 there). ⚠ The kit's reading did not move
    # with it: it is still 6,648 bytes, 124 OVER the chain again, so the resource budget's row
    # carries `chain_misses` once more and the chain is not a bound on this image. The path that
    # sets the reading is not the one the pin shortened, and the reader cannot follow it; it was
    # not identified.
    #
    # 6,492 bytes in the build that writes the numbers and the console lines without `core::fmt`
    # (the zid hex and the locator through `TextOut`, the lines as `LogPart`s): the chain fell 32
    # bytes and the kit's reading, 6,600, fell 48.
    #
    # 6,064 bytes with `CONFIG_WZ_INITIAL_SN_COMPACT` (see the fixed client's row): 428 less. The
    # kit's reading did not move, 6,600, so it is 536 over the chain and the row still carries
    # `chain_misses`.
    #
    # 5,768 bytes with the connect manager's planner call taken as a trait object (see the fixed
    # client's row): 296 less, and the kit's reading fell with it, 6,600 to 6,160, so it is 392 over
    # the chain.
    #
    # 5,224 bytes with the dial handing the slot the function that makes the session's parameters
    # (see the fixed client's row): 544 less. The kit's reading, 6,020, is 796 over the chain.
    #
    # 4,756 bytes with the connect manager's actions as one buffer and its rows reordered in place
    # (see the fixed client's row), 13 frames and 4 calls through a register, the receive's chain
    # under the getter's larger main frame (1,368). The kit's reading is 5,104.
    #
    # 4,204 bytes with the loop's node, factory and host built in the storage's arena (see the
    # fixed client's row): the main frame 816 bytes, from 1,368. The kit's reading is 4,552.
    #
    # 3,388 bytes with the node's set-up and its loop as two functions (see the fixed client's row):
    # the main frame is 176 bytes, the loop under it. The kit's reading is 4,328.
    #
    # 3,372 bytes with the runtime taking no interrupt lock (see the fixed client's row), 16 less.
    #
    # 2,972 bytes once the send's dispatch is one copy that calls the message's encoder through a
    # pointer (`as_encoder`): the dispatch of the reply was inlined with its encoder into a frame of
    # 2,448 bytes, and is a frame of 2,392 under the encoder's own now, 13 frames. The kit's
    # reading is 4,168, 1,196 over the chain.
    Image(
        key="zephyr-client-fixed-get",
        elf=None,
        source="deploy/zephyr-admin-node/overlays/t2g_client_get.conf",
        pattern=r"(?m)^CONFIG_MAIN_STACK_SIZE=(\d+)\s*$",
        unit=1,
        entry="wz_app_main",
        # 6,876 bytes over 11 frames at the SCE pin 9619440966 (2,972 before it): the dispatch of the
        # getter's events (`EventsOf<GetterEvents>`) is a frame of 3,696 bytes, which the pin's codecs
        # made (it was not among the largest frames before), under `dispatch_copied`, with the
        # application layer's dispatch of 520 beneath it. The cause of the frame was not found. 6,888
        # with the word of `str.w rN, [sp, #-4]!` counted.
        #
        # 4,280 bytes over 13 frames once the cause of that frame was found: the final of a get
        # (`ReplyRegistry::fire_final_for`) took the pending entries that reach zero as a table of
        # their own, by value (`BoundedVec::drain_partition`), and moved each out of it again to fire
        # it, so the frame held the table, the copy being built and the entry, each entry holding a
        # sink and a keyexpr; it takes one entry at a time now (`take_next_where`), and the same shape
        # of the timeout sweep and of the liveliness get is mended with it. The GET's own send (the
        # closure of `send_get_parts`, a frame of 3,328 bytes) was a second copy of the same kind: it
        # built the lent `Query` and `Request`, which hold the deployment's extension lists inline at
        # their capacity (1,656 and 2,064 bytes), where the codec's parts form (references and a slice
        # of at most three entries) holds a few words. The largest frames of the chain are now the two
        # decodes of the lent reply, 1,432 (`lend_response`) and 1,416 (`MsgPutIn::decode_into`).
        # At the SCE pin 07cb8c5020 (the one-pass decode, ADR 0077 section 7) the generated decodes
        # write a chain's arm and its list into the message in place and read a frame once: the chain
        # is 2,960 bytes over 11 frames, and the decode of the lent reply is no longer in it.
        #
        # 2,976 bytes over 11 frames once the Response is read as its view (the reply's delivery
        # reads its chains where they lie): 16 more than before, in the frames the delivery's own
        # reads took. The kit's reading, 2,872, was 104 under it, so the resource budget's row did
        # not carry `chain_misses`: the chain was a bound again, for as long as the reading stayed
        # under it.
        #
        # 2,472 bytes over 13 frames once the writer of a response describes its message in the
        # codec's parts form: the chain is the receive path into the engine's turn and the
        # session's send, as the answering clients' is, 96 bytes more for the getter (its entry, 24,
        # the node's drive, 64, and the dialer, 8). The kit's reading did not move, 2,872, so it is
        # 400 OVER the chain, and the resource budget's row carries `chain_misses` once more: the
        # chain is not a bound on this image (the reply sink is still called through a register, and
        # the path under it is not followed).
        # 2,768 on 2026-11-18: the dial into the send of either address family, as the fixed
        # client's row says, 96 bytes over it. 2,760 on 2026-11-19 (the fixed client's row).
        # 2,376 bytes on 2026-11-21, read by Layer Qzk on a build host at the tree
        # that recovers the kit's text (which frame fell was not attributed).
        # 2,740 bytes over 14 frames on 2026-11-30, read by Layer Qzk on a build host at ffa3b2f461:
        # the receive of a reply under the pump task (`read_response` 704, `ReplyView::read_with`
        # 304, `MsgPutView::read_with` 232) to the reading of an extension entry. Which frames grew
        # was not attributed.
        # 2,660 bytes over 14 frames on 2026-11-30, read by Layer Qzk on a build host at
        # c36fb81320: the same receive, `wz_app_main` 80 bytes less once the node is driven where
        # `start` put it.
        # 1,968 bytes over 11 frames on 2026-12-10, read by scripts/kit-lane.sh build at
        # 08dedf8e16: the dial under the session's open, as the fixed client's (8bed594f5f). The
        # receive of a reply is no longer on a chain of direct calls: the executor polls the
        # pump's future through its erased table (`run_among` to `poll_erased`), a call
        # through a register, which the stack bound gate follows and this reader does not.
        peak=1968,
    ),
    # The fixed client over the secure channel (`overlays/t2g_client_tls.conf`, decision D9):
    # the dial completes a TLS 1.3 handshake in Mbed TLS before the session sees a byte, and every
    # record the link reads or writes passes through the channel. Its stack is the overlay's own.
    #
    # `peak` is 7,016 bytes in the image of 2026-10-24: the same dispatch path as the client
    # without the channel (`dispatch_copied`, the observer's drain), 112 bytes deeper, with 14
    # calls through a register not followed (the channel's transport callbacks among them). The
    # kit's own reading of that image over a dial, a handshake and a session is 6,864 bytes, under
    # the chain.
    #
    # 7,432 bytes in the bench host's build of 2026-10-27 over 23 frames, 416 over the figure
    # above, and the same with and without the split of the not-a-Frame dispatch of
    # `wz-session-core` into three steps: the worst chain is the connect manager's dial path
    # (`wz_app_main` 1,920, `ConnectManager::reconcile` 1,280 and two frames of its own, 416 and
    # 112, `SlotDialer::dial_expecting` 1,440, `wz_tls_session_handshake` under it), which the
    # connect manager's changes since 2026-10-24 deepened and which was not bisected. The kit's
    # reading of the image, 6,752 bytes, fell 112 with the split. The hosted Qzb lane runs this
    # gate for the fixed client's overlay only, so this figure is the bench host's.
    Image(
        key="zephyr-client-fixed-tls",
        elf=None,
        source="deploy/zephyr-admin-node/overlays/t2g_client_tls.conf",
        pattern=r"(?m)^CONFIG_MAIN_STACK_SIZE=(\d+)\s*$",
        unit=1,
        entry="wz_app_main",
        # 4,688 bytes over 25 frames at the tree of 2026-11-05 (7,432 when the row was set, on
        # 2026-10-24): the lane did not run this gate on the image, a verify image, so the figure stood
        # while the frames under it fell (the final of a get taking one entry, the dispatch and the
        # codecs' frames). It is the chain through the node's loop, the connect manager and the dial;
        # the handshake beneath the dial is the stack bound's, which follows the calls through a register.
        # 5,152 on 2026-11-18: the node's address and locator text of either family and the send's
        # wider address (deploy/resource_budget.json's row). 5,144 on 2026-11-19 (the fixed
        # client's row).
        # 4,832 bytes on 2026-11-21, read by Layer Qzk on a build host at the tree
        # that recovers the kit's text (which frame fell was not attributed).
        # 5,240 bytes over 25 frames on 2026-11-23, read by Layer Qzk on a build host at the
        # no-heap integration tree: the dial's claim of a slot (`SessionSlots::claim_with`,
        # 1,648 bytes, the largest frame of the image) above the channel's handshake. Which
        # frames grew was not attributed.
        # 4,248 bytes over 25 frames on 2026-11-29, read by scripts/kit-lane.sh build at main
        # 93f372edb with the sealed replies of D21: the dial's claim of a slot
        # (`SessionSlots::claim_with`) is 784 bytes on the admin node's chain; which frames fell
        # here was not attributed.
        peak=4248,
    ),
    # The fixed-memory ADMIN node over Zephyr's sockets and the secure channel on the T2G kit
    # (`overlays/t2g_admin_fixed_tls.conf`, decision D14 of docs/session-lifecycle-intent.md): it listens,
    # takes a session through the channel, answers the verbs and dials a peer it is asked to open by its
    # zid. Its stack is the overlay's own.
    Image(
        key="zephyr-admin-fixed-tls",
        elf=None,
        source="deploy/zephyr-admin-node/overlays/t2g_admin_fixed_tls.conf",
        pattern=r"(?m)^CONFIG_MAIN_STACK_SIZE=(\d+)\s*$",
        unit=1,
        entry="wz_app_main",
        # 35,272 bytes over 9 frames at the first reading of 2026-11-02: `wz_app_main` 2,840, the node's
        # `start` 7,592, `AdminCore::tick` 336 and the connect manager's two frames (272 and 176), the
        # slot dialer's `dial_expecting` 4,920, and under it `spawn_pump` at 19,104, which builds the
        # pump's future by value (the pump table's cell holds it, the stack holds it first). The future
        # holds the session's event sink, and the sink the registries of pending queries and of
        # liveliness snapshots at their default limits (16 and 8). The node asks neither, and
        # `overlays/qemu_admin_fixed_tls.conf` states both as zero: 14,684 bytes over 26 frames, the
        # largest frame the node's `start` at 7,624 and 15 calls through a register on the path not
        # followed. 9,588 with the other limits the node does not use stated as well (keyexpr bytes
        # 128, locator length 32, static connects 2, queryables 2, subscriptions 2, no inbound
        # interests and no remote declarations, 4 peer key aliases, 2 pending replies and finals): the
        # same 26 frames, the largest the node's `start` at 3,968. 9,628 at the SCE pin 9619440966, 9,632 with
        # the word of `str.w rN, [sp, #-4]!` counted.
        # 10,912 on 2026-11-18: `fixed_admin::start` 3,968 to 4,448 and `wz_app_main` 1,760 to 2,120
        # (an `IpAddr`, a `SocketAddr` and a 62-byte locator text of either family), and the send
        # path's wider address (deploy/resource_budget.json's row). 10,920 on 2026-11-19:
        # `fixed_admin::start` 4,448 to 4,456, read alike on origin 07a955b26 (the fixed client's row).
        # 10,552 bytes on 2026-11-21, read by Layer Qzk on a build host at the tree
        # that recovers the kit's text (which frame fell was not attributed).
        # 11,144 bytes over 26 frames on 2026-11-23, read by Layer Qzk on a build host at the
        # no-heap integration tree: `wz_app_main` 2,248, `fixed_admin::start` 4,104, the
        # dial's claim of a slot (`SessionSlots::claim_with`) 1,552 above the channel's
        # handshake. The claim holds the stream driver it makes, which grew by the ring of frames
        # a stream link owes its stream (the fixed client over the channel's row); the rest of
        # the 592 was not attributed.
        # 10,368 bytes over 26 frames on 2026-11-29, read by scripts/kit-lane.sh build at main
        # 93f372edb with D21 and D25: `wz_app_main` 2,016, `fixed_admin::start` 4,336, the dial's
        # claim of a slot (`SessionSlots::claim_with`) 784 above the channel's handshake.
        # 9,832 bytes over 30 frames on 2026-11-30, read by Layer Qzk on a build host at
        # 6a816b6cd1 (SCE pin 8938f9d35e0, the stage-1 machines in their compiled form):
        # `wz_app_main` 2,016 to 1,536, and the worst chain is the receive under the session
        # pump (`drain_declare_replies` 5,016 above a send through the channel's handshake),
        # no longer the dial under `fixed_admin::start`. Which frames fell was not attributed.
        # 8,816 bytes over 30 frames on 2026-12-02, read by scripts/kit-lane.sh build: the admin
        # core's report (`AdminCore::report`) is a body of its own and no longer inlines through
        # the tick into `wz_app_main`, whose frame held the rows it builds and moves into the
        # status, so `wz_app_main` 2,128 to 528 under the same chain (10,416 to 8,816; 2,144 at
        # 0e84586930 against 1,536 at 7f1c008dde, the rows copied twice there).
        # 5,880 bytes over 26 frames on 2026-12-10 (the kit lane's build and Layer Qzk at main
        # 6f3cf01b2a read alike): the receive's drain of a Declare's replies is gone (its frame
        # was 5,016), the answers of an Interest written into a writer (9510a18f32) and the
        # reply stage deleted (271353bba3), so the worst chain is the dial under
        # `fixed_admin::start` (1,032; 4,336 on 2026-11-29, not attributed) again, the claim of a
        # slot 1,072 above the channel's handshake. The largest frame is 2,008.
        peak=5880,
    ),
    # The pico C ABI on the cooperative engine for Zephyr, arm W of the MCU speed matrix
    # (`deploy/zephyr-mcu-speed`, `scripts/mcu-speed.sh`, which runs this row on each image of the
    # arm it builds). The program's main thread opens the session, so the chain held is the one under
    # `z_open`: the engine put together (`Session::assemble`, the registry's sets of face tables
    # and the delivery lane), the dial, and a face's loss and the session's end beneath them
    # (`Core::remove_face`, `Core::end_links`). Every frame of the image is held to half the stack,
    # as in the rows above.
    #
    # The image of 2026-11-22 did not boot: the stack overflowed inside `z_open`, whose chain held
    # `Session::assemble` at 16,128 bytes (the delivery lane built as a value and moved twice)
    # and `Registry::new` at 55,040 (each face's tables, 18 KB, built as a value and moved), and the
    # image's other frames over 8,192 were `Core::remove_face` 36,352, `Registry::give_back` and
    # `Core::end_links` 18,176 each and `FaceRows::lent` 8,960 (docs/coop-mcu-stack.md, findings 10
    # to 12). No `peak` is committed: the image has not been read since the sets and the lane were
    # built where they are kept, so the gate reports the chain until a reading commits it.
    Image(
        key="zephyr-mcu-speed-w",
        elf=None,
        source="deploy/zephyr-mcu-speed/prj.conf",
        pattern=r"(?m)^CONFIG_MAIN_STACK_SIZE=(\d+)\s*$",
        unit=1,
        entry="z_open",
    ),
)

_HEAD = re.compile(r"^([0-9a-f]{8}|[0-9a-f]{16}) <(.*)>:$")
#: An immediate as objdump prints it: decimal in Thumb code, `0x` hex in AArch64 and x86_64 code.
_NUMBER = r"(0x[0-9a-f]+|\d+)"
_SUB_IMM = re.compile(r"\bsub(?:w|\.w)?\s+sp,\s*(?:sp,\s*)?#" + _NUMBER + r"(?:,\s*lsl\s*#(\d+))?")
_PUSH = re.compile(r"\b(?:push|stmdb)(?:\.w)?\s+(?:sp!,\s*)?\{([^}]*)\}")
_MOVW = re.compile(r"\bmovw\s+(r\d+|ip),\s*#(\d+)")
_MOVT = re.compile(r"\bmovt\s+(r\d+|ip),\s*#(\d+)")
_SUB_REG = re.compile(r"\bsub(?:\.w)?\s+sp,\s*sp,\s*(r\d+|ip)")
#: A word stored below sp with the pointer written back (`str.w fp, [sp, #-4]!`): the compiler's way to keep
#: sp eight-byte aligned after an odd number of pushed registers. It lowers sp as a push does, and the kit's
#: watchpoint on the stack found a function at the end of the plain client's worst chain that did exactly
#: this (2026-11-03): each such function was four bytes short in the chain, six of them on that chain were
#: the 24 bytes by which the kit's reading exceeded the bound.
_PREDEC = re.compile(r"\bstr(?:\.w)?\s+\w+,\s*\[sp,\s*#-(\d+)\]!")
#: AArch64: a register pair stored below sp with the pointer written back.
_PAIR_PREDEC = re.compile(r"\bstp\s+\w+,\s*\w+,\s*\[sp,\s*#-(\d+)\]!")
#: x86_64 in AT&T syntax: a register saved, sp lowered by an immediate, and the `add` of a negative
#: one (`0xff..80` as GNU objdump prints -128, `-128` as LLVM's does).
_PUSH_REG = re.compile(r"\bpushq?\s+%\w+")
_SUB_RSP = re.compile(r"\bsubq?\s+\$" + _NUMBER + r",\s*%rsp\b")
_ADD_RSP = re.compile(r"\baddq?\s+\$(0xf[0-9a-f]{15}|-\d+),\s*%rsp\b")
#: The store of zero that touches each page of a probed frame; it lowers nothing.
_PROBE = re.compile(r"\$0x0,\s*\(%rsp\)|\bstr\s+xzr,\s*\[sp\]")
#: The limit a probe loop runs sp down to, set below sp before the loop: on x86_64 from a copy of
#: sp (`mov %rsp,%r11`, then `sub $N,%r11`), on AArch64 at once (`sub x9, sp, #N, lsl #12`).
_SP_COPY = re.compile(r"\bmovq?\s+%rsp,\s*%(\w+)")
_LIMIT_X86 = re.compile(r"\bsubq?\s+\$" + _NUMBER + r",\s*%(\w+)")
_LIMIT_A64 = re.compile(r"\bsub\s+(x\d+),\s*sp,\s*#" + _NUMBER + r"(?:,\s*lsl\s*#(\d+))?")
#: The probe loop's branch back, which ends it.
_LOOP_BACK = re.compile(r"\bj(?:ne|nz)\s|\bb\.ne\s")

#: How many instructions of a function's start are read for its frame.
PROLOGUE = 14


def _number(text: str, shift: str | None = None) -> int:
    """An immediate a pattern captured, shifted left by AArch64's `lsl` where one was."""
    value = int(text, 16) if text.startswith("0x") else int(text)
    return value << int(shift) if shift else value


def frames(disassembly: str) -> list[tuple[int, str]]:
    """`(frame bytes, demangled name)` for each function whose prologue lowers sp."""
    return [(frame, name) for frame, name in prologue_frames(disassembly) if frame]


def prologue_frames(disassembly: str) -> list[tuple[int, str]]:
    """`(frame bytes, demangled name)` for each function of a disassembly, in its order: what its
    prologue lowers sp by, 0 where it lowers none."""
    lines = disassembly.splitlines()
    found: list[tuple[int, str]] = []
    i = 0
    while i < len(lines):
        head = _HEAD.match(lines[i])
        if not head:
            i += 1
            continue
        frame = 0
        regs: dict[str, int] = {}
        sp_copy: str | None = None
        probing = False
        seen = 0
        j = i + 1
        while j < len(lines) and not _HEAD.match(lines[j]) and seen < PROLOGUE:
            line = lines[j]
            j += 1
            if "\t" not in line or _PROBE.search(line):
                continue
            seen += 1
            if probing:
                probing = not _LOOP_BACK.search(line)
                continue
            push = _PUSH.search(line)
            if push:
                frame += 4 * len([r for r in push.group(1).split(",") if r.strip()])
            predec = _PREDEC.search(line)
            if predec:
                frame += int(predec.group(1))
            sub = _SUB_IMM.search(line)
            if sub:
                frame += _number(sub.group(1), sub.group(2))
            pair = _PAIR_PREDEC.search(line)
            if pair:
                frame += int(pair.group(1))
            if _PUSH_REG.search(line):
                frame += 8
            sub_rsp = _SUB_RSP.search(line)
            if sub_rsp:
                frame += _number(sub_rsp.group(1))
            add_rsp = _ADD_RSP.search(line)
            if add_rsp:
                raw = add_rsp.group(1)
                frame += -int(raw) if raw.startswith("-") else (1 << 64) - int(raw, 16)
            copy = _SP_COPY.search(line)
            if copy:
                sp_copy = copy.group(1)
            limit = _LIMIT_X86.search(line)
            if limit and limit.group(2) == sp_copy:
                frame += _number(limit.group(1))
                probing = True
            limit = _LIMIT_A64.search(line)
            if limit:
                frame += _number(limit.group(2), limit.group(3))
                probing = True
            movw = _MOVW.search(line)
            if movw:
                regs[movw.group(1)] = int(movw.group(2))
            movt = _MOVT.search(line)
            if movt and movt.group(1) in regs:
                regs[movt.group(1)] = (int(movt.group(2)) << 16) | (regs[movt.group(1)] & 0xFFFF)
            sub_reg = _SUB_REG.search(line)
            if sub_reg and sub_reg.group(1) in regs:
                frame += regs[sub_reg.group(1)]
        found.append((frame, head.group(2)))
        i = j
    return found


_CALL = re.compile(r"\t(?:bl|b|b\.w)\t([0-9a-f]+) <")
#: A call through a register: `blx rN`, and the tail call through a register, `bx rN`, which the
#: compiler emits where a function's last act is a call through a pointer (a waker's `wake`, a vtable
#: slot) and it has no frame to pop, in any condition of an IT block. `bx lr` is a return, not a call.
#: Reading only `blx` lost the call of a function whose register call became its tail when inlining
#: moved (2026-11-21: `SlotSession::abort` left `hang_up` and ended in `bx r2` into the waker).
REGISTER_CALL = r"bl?x(?:eq|ne|cs|hs|cc|lo|mi|pl|vs|vc|hi|ls|ge|lt|gt|le|al)?(?:\.n|\.w)?\s+(?:r\d+|sl|fp|ip)\s*$"
_INDIRECT = re.compile(r"\t" + REGISTER_CALL)


@dataclass(frozen=True)
class Chain:
    """The deepest chain of direct calls the reader could follow."""

    total: int  # bytes: the sum of the frames along it
    path: tuple[tuple[int, str], ...]  # `(frame, name)` from the root down
    indirect: int  # call sites through a register in the functions on the path


def worst_chain(disassembly: str, entry: str) -> Chain | None:
    """The deepest chain of direct calls under the thread's entry, in bytes.

    The call graph is the one `objdump -d` prints: a `bl`, `b` or `b.w` to an address is an edge
    to the function that holds it, and a `blx` through a register is an edge this cannot follow
    (counted per path so the break is visible, not assumed away). A task the executor polls is
    called through a function pointer, so every [`POLLED_TASK`] function is a root as well, below
    the entry's own frame (the executor's loop is inlined into the entry). Edges into a function
    that ends the program ([`_COLD`]) are not followed.

    It is a statement about the code's direct calls, not a bound on the stack: a call through a
    register, such as the closure a walk hands each record to, is not followed, and a path the
    graph has that no run takes is counted. The figure is held where it was measured so a change
    that moves it is seen; it is not a proof that the stack is enough.
    """
    import bisect

    blocks: list[tuple[int, str, list[str]]] = []
    for line in disassembly.splitlines():
        head = _HEAD.match(line)
        if head:
            blocks.append((int(head.group(1), 16), head.group(2), [line]))
        elif blocks:
            blocks[-1][2].append(line)
    starts = [b[0] for b in blocks]
    frame_of: dict[int, int] = {}
    edges: dict[int, set[int]] = {}
    indirect: dict[int, int] = {}
    for start, _name, lines in blocks:
        found = frames("\n".join(lines))
        frame_of[start] = found[0][0] if found else 0
        targets: set[int] = set()
        for line in lines[1:]:
            call = _CALL.search(line)
            if call:
                at = bisect.bisect_right(starts, int(call.group(1), 16)) - 1
                if at >= 0 and starts[at] != start:
                    targets.add(starts[at])
        edges[start] = targets
        indirect[start] = sum(1 for line in lines[1:] if _INDIRECT.search(line))
    name_of = {b[0]: b[1] for b in blocks}
    cold = {s for s, n in name_of.items() if _COLD.search(n)}

    memo: dict[int, tuple[int, tuple[int, ...]]] = {}
    on_path: set[int] = set()

    def deepest(s: int) -> tuple[int, tuple[int, ...]]:
        if s in memo:
            return memo[s]
        if s in on_path:
            return 0, ()
        on_path.add(s)
        best: tuple[int, tuple[int, ...]] = (0, ())
        for t in edges[s]:
            if t not in cold:
                below = deepest(t)
                if below[0] > best[0]:
                    best = below
        on_path.discard(s)
        memo[s] = (frame_of[s] + best[0], (s, *best[1]))
        return memo[s]

    sys.setrecursionlimit(max(sys.getrecursionlimit(), 20000))
    entries = [s for s, n in name_of.items() if entry in n and frame_of[s] > 0]
    if not entries:
        return None
    root = max(entries, key=lambda s: frame_of[s])
    total, path = deepest(root)
    for s, n in name_of.items():
        if POLLED_TASK in n and frame_of[s] > 0:
            below_total, below_path = deepest(s)
            if frame_of[root] + below_total > total:
                total, path = frame_of[root] + below_total, (root, *below_path)
    return Chain(
        total=total,
        path=tuple((frame_of[s], name_of[s]) for s in path),
        indirect=sum(indirect[s] for s in path),
    )


def judge_chain(
    key: str, stack: int, chain: Chain | None, committed: int | None
) -> tuple[bool, list[str]]:
    """The rule over a worst chain: it fits the declared stack, and it has not moved unseen."""
    if chain is None:
        return False, [f"stack-chain: FAIL {key}: no function with a frame names the task's entry"]
    ok = True
    lines: list[str] = []
    if chain.total > stack:
        lines.append(
            f"stack-chain: FAIL {key}: the worst chain of direct calls is {chain.total} bytes, "
            f"over the {stack}-byte stack"
        )
        ok = False
    if committed is None:
        lines.append(
            f"stack-chain: {key}: no figure is committed for this image; the chain reads "
            f"{chain.total} bytes (commit it as `peak` with the reason it is what it is)"
        )
    elif abs(chain.total - committed) > PEAK_TOLERANCE:
        lines.append(
            f"stack-chain: FAIL {key}: the worst chain of direct calls is {chain.total} bytes, "
            f"the committed figure is {committed} (tolerance {PEAK_TOLERANCE}); a change moved "
            f"the stack, so commit the new figure with the reason"
        )
        ok = False
    lines.append(
        f"stack-chain: {'OK' if ok else 'FAIL'} {key}: worst chain {chain.total} bytes over "
        f"{len(chain.path)} frame(s) against a {stack}-byte stack"
        + (f", committed {committed}" if committed is not None else "")
        + f"; {chain.indirect} call(s) through a register on the path are not followed"
    )
    # A finding asks for the reason the chain moved, which only the whole chain gives: a failing
    # image prints every frame with its whole name, since a generic prefix of a hundred
    # characters names one type and hides which of its functions the frame is.
    shown = chain.path if not ok else chain.path[:6]
    for frame, name in shown:
        lines.append(f"stack-chain:   +{frame:5d} {name if not ok else name[:100]}")
    return ok, lines


def declared_stack(image: Image, root: Path) -> int:
    """The image's task stack in bytes, read from its source; SystemExit if not found once."""
    path = root / image.source
    if not path.is_file():
        raise SystemExit(f"stack-frame: {image.key}: {image.source} is not a file")
    found = re.findall(image.pattern, path.read_text())
    if len(found) != 1:
        raise SystemExit(
            f"stack-frame: {image.key}: {image.source} declares the task stack {len(found)} "
            f"times by `{image.pattern}`, and the gate reads it once"
        )
    stack = int(found[0]) * image.unit
    if stack <= 0:
        raise SystemExit(f"stack-frame: {image.key}: the declared stack is {stack} bytes")
    return stack


def judge(
    key: str, stack: int, entry: str, found: list[tuple[int, str]]
) -> tuple[bool, list[str]]:
    """The rule over a list of frames; `(ok, report lines)`."""
    budget = stack * BUDGET_NUM // BUDGET_DEN
    lines: list[str] = []
    ok = True
    if len(found) < MIN_FRAMED_FUNCTIONS:
        lines.append(
            f"stack-frame: FAIL {key}: {len(found)} function(s) with a frame (need "
            f"{MIN_FRAMED_FUNCTIONS}); the disassembly was not understood, which is not "
            f"the same as small frames"
        )
        return False, lines
    entries = [f for f in found if entry in f[1]]
    if not entries:
        lines.append(
            f"stack-frame: FAIL {key}: no function named `{entry}` has a frame, so the task's "
            f"own frame was not judged"
        )
        ok = False
    ranked = sorted(found, reverse=True)
    biggest, name = ranked[0]
    over = [f for f in ranked if f[0] > budget]
    for frame, fname in over:
        lines.append(
            f"stack-frame: FAIL {key}: a frame of {frame} bytes ({fname[:120]}) is over the "
            f"budget {budget} bytes, half of the {stack}-byte task stack"
        )
        ok = False
    lines.append(
        f"stack-frame: {'OK' if ok else 'FAIL'} {key}: largest frame {biggest} bytes "
        f"({name[:90]}) against a {stack}-byte stack, budget {budget}"
        + (f"; task entry {max(e[0] for e in entries)} bytes" if entries else "")
        + f"; {len(found)} function(s) with a frame"
    )
    return ok, lines


def objdump(chosen: str | None) -> str:
    if chosen:
        return chosen
    for name in ("arm-none-eabi-objdump", "llvm-objdump", "rust-objdump"):
        path = shutil.which(name)
        if path:
            return path
    raise SystemExit("stack-frame: no objdump on PATH (arm-none-eabi-objdump, llvm-objdump)")


def check(key: str, elf_arg: str | None, objdump_arg: str | None) -> int:
    image = next((i for i in IMAGES if i.key == key), None)
    if image is None:
        raise SystemExit(f"stack-frame: unknown image `{key}` (have {[i.key for i in IMAGES]})")
    if image.elf is None and not elf_arg:
        raise SystemExit(f"stack-frame: {key}: its ELF is built where the caller says; pass --elf")
    elf = Path(elf_arg) if elf_arg else ROOT / str(image.elf)
    if not elf.is_file():
        raise SystemExit(f"stack-frame: {key}: {elf} is not built")
    proc = subprocess.run(
        [objdump(objdump_arg), "-d", "-C", str(elf)], capture_output=True, text=True, check=False
    )
    if proc.returncode != 0:
        raise SystemExit(f"stack-frame: {key}: objdump failed: {proc.stderr[-300:]}")
    stack = declared_stack(image, ROOT)
    ok, report = judge(key, stack, image.entry, frames(proc.stdout))
    chain_ok, chain_report = judge_chain(
        key, stack, worst_chain(proc.stdout, image.entry), image.peak
    )
    print("\n".join(report + chain_report))
    return 0 if ok and chain_ok else 1


def population() -> int:
    for image in IMAGES:
        stack = declared_stack(image, ROOT)
        print(f"stack-frame: {image.key}: declared stack {stack} bytes ({image.source})")
    print(f"stack-frame: population OK -- {len(IMAGES)} image(s), each stack read once from its source")
    return 0


# A prologue of each shape the reader knows, as `objdump -d` prints it.
_FIXTURE = """\
00001000 <big_sub_w>:
    1000:\te92d 4ff0 \tstmdb\tsp!, {r4, r5, r6, r7, r8, r9, sl, fp, lr}
    1004:\tf5ad 6d80 \tsub.w\tsp, sp, #1024\t@ 0x400
    1008:\t4770      \tbx\tlr

00002000 <movw_movt_sub>:
    2000:\tb5f0      \tpush\t{r4, r5, r6, r7, lr}
    2002:\tf24 0c40 \tmovw\tip, #16448\t@ 0x4040
    2006:\tf2c0 0c01 \tmovt\tip, #1
    200a:\tebad 0d0c \tsub.w\tsp, sp, ip
    200e:\t4770      \tbx\tlr

00003000 <small_sub>:
    3000:\tb580      \tpush\t{r7, lr}
    3002:\tb082      \tsub\tsp, #8
    3004:\t4770      \tbx\tlr

00004000 <no_frame>:
    4000:\t4770      \tbx\tlr

00006000 <aligned_push>:
    6000:\tb5f0      \tpush\t{r4, r5, r6, r7, lr}
    6002:\taf03      \tadd\tr7, sp, #12
    6004:\tf84d bd04 \tstr.w\tfp, [sp, #-4]!
    6008:\tbdf0      \tpop\t{r4, r5, r6, r7, pc}
"""


# The prologues of a host library, as GNU objdump prints them: x86_64 in AT&T syntax, AArch64.
_HOST_FIXTURE = """\
0000000000010000 <x86_pushes_and_sub>:
   10000:\t55                   \tpush   %rbp
   10001:\t41 57                \tpush   %r15
   10003:\t53                   \tpush   %rbx
   10004:\t48 81 ec 98 15 00 00 \tsub    $0x1598,%rsp
   1000b:\tc3                   \tret

0000000000011000 <x86_unrolled_probes>:
   11000:\t55                   \tpush   %rbp
   11001:\t41 57                \tpush   %r15
   11003:\t41 56                \tpush   %r14
   11005:\t41 55                \tpush   %r13
   11007:\t41 54                \tpush   %r12
   11009:\t53                   \tpush   %rbx
   1100a:\t48 81 ec 00 10 00 00 \tsub    $0x1000,%rsp
   11011:\t48 c7 04 24 00 00 00 \tmovq   $0x0,(%rsp)
   11019:\t48 81 ec 00 10 00 00 \tsub    $0x1000,%rsp
   11020:\t48 c7 04 24 00 00 00 \tmovq   $0x0,(%rsp)
   11028:\t48 81 ec 00 10 00 00 \tsub    $0x1000,%rsp
   1102f:\t48 c7 04 24 00 00 00 \tmovq   $0x0,(%rsp)
   11037:\t48 81 ec 00 10 00 00 \tsub    $0x1000,%rsp
   1103e:\t48 c7 04 24 00 00 00 \tmovq   $0x0,(%rsp)
   11046:\t48 81 ec 68 24 00 00 \tsub    $0x2468,%rsp
   1104d:\tc3                   \tret

0000000000012000 <x86_probe_loop>:
   12000:\t49 89 e3             \tmov    %rsp,%r11
   12003:\t49 81 eb 00 90 00 00 \tsub    $0x9000,%r11
   1200a:\t48 81 ec 00 10 00 00 \tsub    $0x1000,%rsp
   12011:\t48 c7 04 24 00 00 00 \tmovq   $0x0,(%rsp)
   12019:\t4c 39 dc             \tcmp    %r11,%rsp
   1201c:\t75 ec                \tjne    1200a <x86_probe_loop+0xa>
   1201e:\t48 81 ec e8 01 00 00 \tsub    $0x1e8,%rsp
   12025:\tc3                   \tret

0000000000013000 <x86_add_of_minus_128>:
   13000:\t53                   \tpush   %rbx
   13001:\t48 83 c4 80          \tadd    $0xffffffffffffff80,%rsp
   13005:\tc3                   \tret

0000000000014000 <x86_no_frame>:
   14000:\t49 89 fb             \tmov    %rdi,%r11
   14003:\t49 83 eb 01          \tsub    $0x1,%r11
   14007:\tc3                   \tret

0000000000020000 <a64_pair_and_sub>:
   20000:\ta9bf7bfd \tstp\tx29, x30, [sp, #-16]!
   20004:\t910003fd \tmov\tx29, sp
   20008:\td10c03ff \tsub\tsp, sp, #0x300
   2000c:\td65f03c0 \tret

0000000000021000 <a64_shifted_sub>:
   21000:\ta9be7bfd \tstp\tx29, x30, [sp, #-32]!
   21004:\tf9000bf3 \tstr\tx19, [sp, #16]
   21008:\td1400bff \tsub\tsp, sp, #0x2, lsl #12
   2100c:\tf90003ff \tstr\txzr, [sp]
   21010:\td111c3ff \tsub\tsp, sp, #0x470
   21014:\td65f03c0 \tret

0000000000022000 <a64_probe_loop>:
   22000:\ta9bf7bfd \tstp\tx29, x30, [sp, #-16]!
   22004:\td14027e9 \tsub\tx9, sp, #0x9, lsl #12
   22008:\td14007ff \tsub\tsp, sp, #0x1, lsl #12
   2200c:\teb2963ff \tcmp\tsp, x9
   22010:\tf90003ff \tstr\txzr, [sp]
   22014:\t54ffffa1 \tb.ne\t22008 <a64_probe_loop+0x8>
   22018:\td10783ff \tsub\tsp, sp, #0x1e0
   2201c:\td65f03c0 \tret
"""

# A small program as `objdump -d -C` prints it: `entry` (frame 24) calls `mid` (frame 40, which
# calls `leaf`, frame 16), calls `std::panicking::panic_fmt` (frame 520, the end of the
# program) and makes one call through a register; `poll_erased::<task>` (frame 72) is called by
# nothing and calls `leaf`.
_CHAIN_FIXTURE = """\
00001000 <entry>:
    1000:\tb580      \tpush\t{r7, lr}
    1002:\tb084      \tsub\tsp, #16
    1004:\tf000 f8fc \tbl\t2000 <mid>
    1008:\tf000 f8fc \tbl\t4000 <std::panicking::panic_fmt>
    100c:\t4790      \tblx\tr2
    100e:\tbd80      \tpop\t{r7, pc}

00002000 <mid>:
    2000:\tb580      \tpush\t{r7, lr}
    2002:\tb08a      \tsub\tsp, #32
    2004:\tf000 f8fc \tbl\t3000 <leaf>
    2008:\tbd80      \tpop\t{r7, pc}

00003000 <leaf>:
    3000:\tb580      \tpush\t{r7, lr}
    3002:\tb082      \tsub\tsp, #8
    3004:\tbd80      \tpop\t{r7, pc}

00004000 <std::panicking::panic_fmt>:
    4000:\tb580      \tpush\t{r7, lr}
    4002:\tf5ad 7d00 \tsub.w\tsp, sp, #512
    4006:\tbd80      \tpop\t{r7, pc}

00005000 <executor::poll_erased::<task>>:
    5000:\tb580      \tpush\t{r7, lr}
    5002:\tb090      \tsub\tsp, #64
    5004:\tf000 f8fc \tbl\t3000 <leaf>
    5008:\tbd80      \tpop\t{r7, pc}
"""


def selftest() -> int:
    failures: list[str] = []

    def expect(label: str, got: object, want: object) -> None:
        if got != want:
            failures.append(f"{label}: got {got!r}, want {want!r}")

    read = dict((name, frame) for frame, name in frames(_FIXTURE))
    expect("sub.w after a nine-register push", read.get("big_sub_w"), 36 + 1024)
    expect("movw/movt behind sub sp, sp, ip", read.get("movw_movt_sub"), 20 + 65536 + 16448)
    expect("a small sub", read.get("small_sub"), 8 + 8)
    expect("a function with no frame is absent", "no_frame" in read, False)
    expect("a word stored below sp with write-back is a frame word", read.get("aligned_push"), 20 + 4)
    host = dict((name, frame) for frame, name in prologue_frames(_HOST_FIXTURE))
    expect("x86_64: three pushes and a sub", host.get("x86_pushes_and_sub"), 24 + 0x1598)
    expect("x86_64: four unrolled probes past six pushes, the last sub still read",
           host.get("x86_unrolled_probes"), 48 + 4 * 4096 + 0x2468)
    expect("x86_64: a probe loop takes its limit, not its page again", host.get("x86_probe_loop"),
           0x9000 + 0x1E8)
    expect("x86_64: the add of -128", host.get("x86_add_of_minus_128"), 8 + 128)
    expect("x86_64: a register sub not from sp is no frame", host.get("x86_no_frame"), 0)
    expect("aarch64: a pair written back and a sub", host.get("a64_pair_and_sub"), 16 + 0x300)
    expect("aarch64: a shifted sub past a probe", host.get("a64_shifted_sub"), 32 + 0x2000 + 0x470)
    expect("aarch64: a probe loop takes its limit, not its page again", host.get("a64_probe_loop"),
           16 + 0x9000 + 0x1E0)
    expect("a function with no frame is absent from frames", "x86_no_frame" in dict(
        (name, frame) for frame, name in frames(_HOST_FIXTURE)), False)

    many = [(100, f"f{i}") for i in range(MIN_FRAMED_FUNCTIONS)]
    ok, _ = judge("t", 16384, "f0", many + [(4816, "task_entry")])
    expect("a frame at 29 percent of the stack passes", ok, True)
    ok, report = judge("t", 16384, "task_entry", many + [(28056, "task_entry")])
    expect("the Round 3318 frame (28056 on 16384) fails", ok, False)
    expect("the failing frame is named", any("28056" in line for line in report), True)
    ok, _ = judge("t", 16384, "task_entry", many + [(8192, "task_entry")])
    expect("a frame at exactly half passes", ok, True)
    ok, _ = judge("t", 16384, "task_entry", many + [(8193, "task_entry")])
    expect("a frame one byte over half fails", ok, False)
    ok, report = judge("t", 16384, "wz_task", many)
    expect("a task entry that has no frame fails", ok, False)
    expect("and says so", any("no function named" in line for line in report), True)
    ok, report = judge("t", 16384, "f0", many[:3])
    expect("an image with almost no frames is refused", ok, False)
    expect("and not read as small frames", any("not understood" in line for line in report), True)

    chain = worst_chain(_CHAIN_FIXTURE, "entry")
    expect("the fixture has a chain", chain is not None, True)
    if chain is not None:
        expect(
            "the polled task below the entry's frame is the worst chain (24 + 72 + 16)",
            chain.total,
            112,
        )
        expect(
            "and the path names the task, not the direct callee",
            [name for _, name in chain.path],
            ["entry", "executor::poll_erased::<task>", "leaf"],
        )
        expect("a call through a register on the path is counted", chain.indirect, 1)
        ok, _ = judge_chain("t", 4096, chain, 112)
        expect("a chain at its committed figure fits", ok, True)
        ok, _ = judge_chain("t", 4096, chain, 112 + PEAK_TOLERANCE)
        expect("a figure within the tolerance fits", ok, True)
        ok, report = judge_chain("t", 4096, chain, 112 + PEAK_TOLERANCE + 1)
        expect("a figure one byte past the tolerance is a finding", ok, False)
        expect("and says to commit the new one", any("commit" in line for line in report), True)
        ok, report = judge_chain("t", 111, chain, 112)
        expect("a chain over the stack fails", ok, False)
        ok, _ = judge_chain("t", 4096, chain, None)
        expect("an image with no committed figure is reported and passes", ok, True)
    ok, _ = judge_chain("t", 4096, worst_chain(_CHAIN_FIXTURE, "no_such_entry"), 112)
    expect("an entry with no frame is refused", ok, False)

    if failures:
        for failure in failures:
            print(f"stack-frame: selftest FAIL -- {failure}")
        return 1
    print(
        "stack-frame: selftest OK -- reads a nine-register push with a large sub.w, the "
        "movw/movt pair behind a register sub, a small sub, and a function with no frame; "
        "refuses the Round 3318 frame, a frame one byte over half, a task entry without a "
        "frame and an image with almost none, past two clean controls (4,816 bytes on "
        "16 KiB, and exactly half); follows a chain through a polled task past a panic, "
        "counts a call through a register, and refuses a chain over the stack and a figure "
        "past the tolerance; reads x86_64's pushes, subs, unrolled probes, probe loop and add of "
        "-128, and aarch64's written-back pair, shifted sub and probe loop"
    )
    return 0


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__.split("\n", 1)[0])
    mode = parser.add_mutually_exclusive_group(required=True)
    mode.add_argument("--check", metavar="KEY", help="judge one built image")
    mode.add_argument("--population", action="store_true", help="read every declared stack")
    mode.add_argument("--selftest", action="store_true", help="drive the reader and the rule")
    mode.add_argument("--list", action="store_true", help="print the image keys")
    parser.add_argument("--elf", help="the built ELF, for an image whose build dir is the caller's")
    parser.add_argument("--objdump", help="the objdump of the toolchain that linked the ELF")
    args = parser.parse_args()
    if args.list:
        print("\n".join(i.key for i in IMAGES))
        return 0
    if args.selftest:
        return selftest()
    if args.population:
        return population()
    return check(args.check, args.elf, args.objdump)


if __name__ == "__main__":
    sys.path.insert(0, str(Path(__file__).resolve().parent))
    import tool_memory

    tool_memory.hold(__file__)
    sys.exit(main())

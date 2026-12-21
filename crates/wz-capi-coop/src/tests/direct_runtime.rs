// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The runtime of a session whose read steps every face and every group itself (`direct`): no
//! link and no group runs as a task, whether the session dials, listens, joins groups or reads on
//! a thread beside the program's calls, so the runtime is made of no cell
//! (`CoopRuntime::placed`), and the build links no walk that polls, settles or drops a task.

use wz_runtime_posix::host;

#[cfg(not(wz_on_use))]
use crate::arena::{AllocatorMemory, ArenaPlan, SessionArena};
use crate::engine::RuntimeTables;

/// The runtime `tables` are for, made as an open makes it (placed in a span of its arena, or of
/// the allocator where the session's tables take their memory on use), holds no cell: a spawn on
/// it is refused, counted, and a pass runs nothing.
fn assert_no_cell(tables: RuntimeTables) {
    #[cfg(not(wz_on_use))]
    let (runtime, local) = {
        let bytes = tables
            .placed_bytes::<host::Clock>()
            .expect("a span of the tables' rows");
        let mut plan = ArenaPlan::vacant();
        plan.holding_runtime(bytes).expect("the span fits");
        let arena = SessionArena::reserve(&plan, &AllocatorMemory).expect("the host has it");
        // SAFETY: the arena was reserved by `plan`, whose one span is made of it once.
        let at = unsafe { arena.laid(plan.head_bytes()) }
            .span(wz_session_core::bounded::At::START, bytes);
        // SAFETY: the plan laid the span out for this runtime alone.
        let place = unsafe { arena.runtime_place(at, bytes) };
        // SAFETY: the span is the one the plan laid out of the runtime's bytes, at an arena's
        // alignment.
        unsafe { tables.laid_runtime(host::Clock, place) }
    };
    #[cfg(wz_on_use)]
    let (runtime, local) = tables
        .made(host::Clock)
        .expect("the allocator has room for the runtime");
    assert!(
        local.try_spawn_local(async { 1u8 }).is_err(),
        "no cell for any task"
    );
    let refused = runtime.task_refusals();
    assert_eq!(
        refused.no_task_cell.saturating_add(refused.too_large),
        1,
        "the refusal is counted"
    );
    local.run_until_idle();
    assert_eq!(
        local.live_local_task_count(),
        0,
        "nothing was placed to run"
    );
}

/// The runtime a session opens holds no cell, whether it dials, listens or joins groups: each
/// face's and each group's session lies in the engine and is stepped by the read. Turned red by a
/// runtime made with a cell, whose walks poll and drop a task, or one that took the spawn.
#[test]
fn a_sessions_runtime_is_of_no_cell() {
    assert_no_cell(RuntimeTables);
}

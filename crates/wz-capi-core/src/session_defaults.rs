// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! What a session applies itself above its links, as the open plan compiles it
//! (`wz_open_plan::session_defaults`), and the one part of it this engine carries out at the
//! open: making the shared-memory subsystem of the process when the document asks for it then.

pub use wz_open_plan::session_defaults::*;

/// Make the shared-memory subsystem now when `mode` asks for it. The open of every session the
/// engine makes calls it, a node's as well; a build without the shared-memory transport has no
/// subsystem to make, as upstream's built without shared memory has none.
pub fn init_shared_memory(mode: ShmInit) {
    #[cfg(feature = "transport-shm")]
    if mode == ShmInit::Init {
        wz_runtime_tokio::shm_buffer::init();
    }
    #[cfg(not(feature = "transport-shm"))]
    let _ = mode;
}

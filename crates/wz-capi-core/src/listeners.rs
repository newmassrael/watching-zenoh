// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The set of C listeners declared on one C-level entity is the session core's
//! (`wz_session_core::listener_set`): it names no engine and no ABI. Re-exported here so the paths
//! of the zenoh-c ABI stay.

pub use wz_session_core::listener_set::ListenerSet;

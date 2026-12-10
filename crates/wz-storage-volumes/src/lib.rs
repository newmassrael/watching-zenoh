// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The volume a host of wz's storage manager resolves a name to, on whichever engine its session
//! runs: a backend's name and its parameters, or a volume a storage manager's document declares
//! ([`volume_build`]), resolved to the in-memory volume wz-storage carries, the filesystem volume
//! (`wz-storage-filesystem`, with `storage-backend-filesystem`) or a volume loaded from a library
//! at run time (`dynamic_volume`, with `storage-mgr-dynamic-volume-loading`).
//!
//! Each implements wz-storage's `Volume` seam and none names a session, so the tokio engine's
//! storage manager and the Rust API's (`wz-storage-host`) resolve the same names to the same
//! volumes.

pub mod volume_build;

// A volume loaded from a library at run time through the volume ABI.
#[cfg(all(unix, feature = "storage-mgr-dynamic-volume-loading"))]
pub mod dynamic_volume;

// The door a unit test whose fixture is another member's cdylib goes through.
#[cfg(all(test, unix, feature = "storage-mgr-dynamic-volume-loading"))]
mod built_fixture;

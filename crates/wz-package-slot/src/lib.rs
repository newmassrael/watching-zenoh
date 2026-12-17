// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The build that links no package: [`Selected`] states the face it is built with and nothing else,
//! so every point is the preset's (docs/design/package-extension-points.md, section 1).

#![no_std]
#![forbid(unsafe_code)]

/// What the build links in a package's place.
pub struct Selected;

impl wz_package_face::Package for Selected {
    const FACE_MAJOR: u16 = wz_package_face::MAJOR;
    const FACE_REVISION: u32 = wz_package_face::REVISION;
}

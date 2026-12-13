// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! A file of the host read whole into the heap: the one door the C ABIs read a file through, which
//! answers a full heap ([`ReadRefused::NoMemory`]) where `std::fs` would end the program. The
//! host's own calls (`wz-host-sync`), with `std` or without (`os-sys`); an image has no files.

pub use wz_host_sync::file::{read, read_as_fopen, ReadRefused};

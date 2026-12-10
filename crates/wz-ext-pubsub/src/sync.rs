// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The lock the cache ring and the subscriber's state are under: the host's (`wz-host-sync`), with
//! `std` or without, which takes no memory when it is first taken on any host. A panic of its
//! holder lets it go as it was left; nothing reads it as poisoned. The ring and the subscriber's
//! state are taken at many sites, a publication's and an advanced subscriber's, none of them a
//! plain subscriber's receive, so each take is `Mutex::lock_called`, a call of the host lock's one
//! body.

pub(crate) use wz_host_sync::{CalledGuard, Mutex};

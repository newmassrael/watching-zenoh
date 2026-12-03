// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! Which upstream's advanced publisher and subscriber a host keeps: zenoh's (the Rust and zenoh-c
//! hosts) or zenoh-pico's (the zenoh-pico C ABI). The two agree on the wire's grammar and differ
//! in a few rules; each rule reads this, so the one body keeps both and a door hands the one its
//! preset is.

/// The upstream whose rules an advanced entity follows where zenoh and zenoh-pico differ.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum AdvancedContract {
    /// zenoh's (`zenoh-ext`).
    #[default]
    Zenoh,
    /// zenoh-pico's (`vendor/zenoh-pico/src/api/advanced_publisher.c` and
    /// `advanced_subscriber.c`).
    ZenohPico,
}

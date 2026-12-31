// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! A table of the layout 1, kept as it was written: every library that reads layout 1 opens it, whatever
//! layouts come after (`super::tests`). It is never made anew; a later layout keeps one of its own beside
//! it.
//!
//! What it states, as a document says it:
//!
//! ```json5
//! { mode: "client", connect: { endpoints: ["tcp/${device:router}:7447"] },
//!   scouting: { multicast: { enabled: false } },
//!   transport: { link: { tx: { queue: { congestion_control: { drop: { wait_before_drop: 500000 } } } } } },
//!   zext: { "owned-address": "192.0.2.7", policies: { "send-without-link": "refuse" },
//!           limits: { MAX_SUBSCRIPTIONS: 1 } } }
//! ```
//!
//! Its maker's digest is of no library: 0 to 31.

/// The bytes, four to a word, the first of them its lowest.
pub(super) static TABLE: [u32; 71] = [
    0x0000_0038,
    0x0000_0000,
    0x0000_0001,
    0x0000_011c,
    0x0302_0100,
    0x0706_0504,
    0x0b0a_0908,
    0x0f0e_0d0c,
    0x1312_1110,
    0x1716_1514,
    0x1b1a_1918,
    0x1f1e_1d1c,
    0x0000_0004,
    0x0000_0000,
    0x0001_0002,
    0x0000_0028,
    0x0000_0024,
    0x0000_0011,
    0x646e_6573,
    0x7469_772d,
    0x7475_6f68,
    0x6e69_6c2d,
    0x0000_006b,
    0x0000_0006,
    0x7566_6572,
    0x0000_6573,
    0x0001_0003,
    0x0000_0028,
    0x0000_0024,
    0x0000_0011,
    0x5f58_414d,
    0x5342_5553,
    0x5049_5243,
    0x4e4f_4954,
    0x0000_0053,
    0x0000_0000,
    0x0000_0001,
    0x0000_0000,
    0x0001_0004,
    0x0000_0050,
    0x0000_0010,
    0x0000_0040,
    0x0000_0006,
    0x6569_6c63,
    0x0000_746e,
    0x0000_0024,
    0x0000_0041,
    0x0000_0019,
    0x2f70_6374,
    0x6564_7b24,
    0x6563_6976,
    0x756f_723a,
    0x7d72_6574,
    0x3434_373a,
    0x0000_0037,
    0x0000_0010,
    0x0000_0045,
    0x0000_0005,
    0x736c_6166,
    0x0000_0065,
    0x0001_0006,
    0x0000_000c,
    0x0000_0008,
    0x0000_0004,
    0x0702_00c0,
    0x0001_0007,
    0x0000_0010,
    0x0000_000c,
    0x0000_0001,
    0x0007_a120,
    0x0000_0000,
];

//
// Copyright (c) 2023 ZettaScale Technology
//
// This program and the accompanying materials are made available under the
// terms of the Eclipse Public License 2.0 which is available at
// http://www.eclipse.org/legal/epl-2.0, or the Apache License, Version 2.0
// which is available at https://www.apache.org/licenses/LICENSE-2.0.
//
// SPDX-License-Identifier: EPL-2.0 OR Apache-2.0
//
// Contributors:
//   ZettaScale Zenoh Team, <zenoh@zettascale.tech>
//
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
// Modified by newmassrael in 2026 for watching-zenoh. Derived from zenoh-shm 1.10.2, file
// src/watchdog/mod.rs (https://github.com/eclipse-zenoh/zenoh, tag 1.10.2).

tested_crate_module!(periodic_task);
tested_crate_module!(validator);
tested_crate_module!(confirmator);

/// Let the watchdog of this process give up on no buffer from here on. Between a sender's last hold
/// of a buffer and the receiver's first nobody confirms it, so what a receiver reads is a matter of how
/// long the host leaves its thread, which a test whose sessions keep no host's time does not judge.
#[cfg(feature = "test-support")]
pub fn stand_still() {
    // One interval that never ends: the check a validator makes as it starts finds nothing to check.
    *validator::GLOBAL_VALIDATOR.write() =
        validator::WatchdogValidator::new(std::time::Duration::MAX);
}

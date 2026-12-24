// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The tests of this crate whose subject is the host itself, as one executable: the demo run as a
//! process of its own, so what is judged is its command line, what it writes and its exit status.
//! A test of a file is `files::<name>::<test>`. What a session of the demo does once its arguments
//! are read is asked of its library, in the crate's own tests.

mod files;
mod program;

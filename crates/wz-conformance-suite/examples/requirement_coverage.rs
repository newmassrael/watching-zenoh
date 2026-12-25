// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! Prints each sentence of the conformance requirements with the test cases that ask it, and why
//! none does where none does, as Markdown tables read from the suite's files.

use wz_conformance_suite::coverage::Coverage;

fn main() -> Result<(), String> {
    print!("{}", Coverage::committed()?);
    Ok(())
}

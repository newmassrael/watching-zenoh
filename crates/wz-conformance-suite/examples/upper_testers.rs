// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! Prints what each upper tester of the conformance suite can be asked, which test purpose stands
//! above which library, and what is not built, as Markdown tables read from the suite's files.

use wz_conformance_suite::upper::Count;

fn main() -> Result<(), String> {
    print!("{}", Count::committed()?);
    Ok(())
}

// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! Prints the document of the abstract test suite, which imports every test case and executes it, for
//! a tool that reads it as a file.

use wz_conformance_suite::ats::committed_suite_document;

fn main() -> Result<(), String> {
    print!("{}", committed_suite_document()?);
    Ok(())
}

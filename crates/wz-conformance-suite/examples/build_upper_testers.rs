// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! Builds the program of every upper tester of the conformance suite and prints a line for each, of
//! three columns with a tab between them: its id, the implementation under test, and the absolute
//! path of the program, or `not built: ` and why. The build's own output goes to the standard error.
//! Ends with 1 when one was not built.
//!
//! The lines are a contract with the programs of other repositories that read them: a column is
//! added after the last one, and none is changed, moved or taken away.
//!
//! ```text
//! cargo run --quiet -p wz-conformance-suite --example build_upper_testers
//! ```

use std::io;
use std::process::ExitCode;

use wz_conformance_suite::programs::build;
use wz_conformance_suite::upper::UpperTesterFile;

fn main() -> Result<ExitCode, String> {
    let file = UpperTesterFile::committed()?;
    let fixture = wz_codegen_build::try_ensure_fixture;
    let all = build(&file, fixture, &mut io::stdout())
        .map_err(|e| format!("the places could not be printed: {e}"))?;
    Ok(if all {
        ExitCode::SUCCESS
    } else {
        ExitCode::FAILURE
    })
}

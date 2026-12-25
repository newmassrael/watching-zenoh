// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

#[path = "../../../../ut-zenoh/tests/system/files/rust_api_rows.rs"]
mod rust_api_rows;
/// The rows every upper tester is asked, one source for each implementation; the node on the other
/// end is this package's `zenoh`.
#[path = "../../../../../crates/wz-integration-tests/tests/system/files/upper_tester.rs"]
mod upper_tester;
mod upper_tester_on_wz;

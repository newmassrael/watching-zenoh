// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The CPU an open's walk of its config takes, read on the host's clock: what a build that lays
//! every open out from its config pays at each open over one that opens by a region. The host's
//! clock is the subject, so the measurement lies apart from the plans the simulated world holds
//! (`tests::arena`), whose walk it times (`plan_into`).

use wz_session_core::limits::SessionLimits;

use super::arena::{dialer_client, plan_into};
use super::client_config;
use super::sim::{SetClock, SimEngine, SimLinks};
use crate::CoopConfig;

/// The CPU an open by its config's rows takes to lay its plan out (`PlanFrom::Config`): the rows
/// its limits size, the runtime's span and the places after them, on the plan the open makes
/// (`arena::OpenPlan`), against what an open by a region took to admit the same config
/// (`RegionSet::admitted`), for a client and a listener, with a place of the ABI's. Run with
/// `cargo test -p wz-capi-coop --features runtime-plan --lib --config 'profile.test.opt-level=3'
/// tests::open_walk_time -- --ignored --nocapture`.
#[test]
#[ignore = "a measurement printed for reading, not a check"]
fn the_walk_of_an_open_measured() {
    use crate::arena::{
        admitted_faces, admitted_handshakes, HeldPlaces, OpenPlan, OpenRegions, PlanShape,
        RegionSet,
    };
    use std::hint::black_box;
    use std::time::Instant;

    const TIMES: u32 = 200_000;
    let held = HeldPlaces::handle(core::alloc::Layout::from_size_align(40, 8).expect("a layout"));
    let listener = CoopConfig {
        listen: vec![String::from("tcp/127.0.0.1:7447")],
        max_faces: admitted_faces(&SessionLimits::BUILD).expect("the build admits faces"),
        accept_pending: admitted_handshakes(&SessionLimits::BUILD)
            .expect("the build admits handshakes"),
        limits: SessionLimits::BUILD,
        ..client_config()
    };
    for (name, config) in [("client", dialer_client(1)), ("listener", listener)] {
        let laid =
            SimEngine::open_regions(SessionLimits::BUILD, [Ok(PlanShape::of(&config))], held);
        let regions: &OpenRegions = &laid;
        let begun = Instant::now();
        for _ in 0..TIMES {
            let mut open = OpenPlan::blank();
            let walked = plan_into::<SimLinks, SetClock, 0>(&mut open, black_box(&config), &held);
            black_box(walked.is_ok());
            black_box(&open);
        }
        let walk = begun.elapsed() / TIMES;
        let begun = Instant::now();
        for _ in 0..TIMES {
            black_box(regions.admitted(black_box(&config)).is_ok());
        }
        let admit = begun.elapsed() / TIMES;
        std::println!("open-walk: {name}: walk {walk:?}, admission by a region {admit:?}");
    }
}

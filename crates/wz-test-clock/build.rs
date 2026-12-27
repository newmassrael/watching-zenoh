// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! Compiles the library every process on the clock loads (`c/shim.c`), which the program carries,
//! and the C program its tests run on the clock (`c/probe.c`).

use std::env;
use std::path::Path;

fn main() {
    println!("cargo:rerun-if-changed=c");
    if env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("linux") {
        return;
    }
    let out = env::var("OUT_DIR").expect("set by cargo");
    let compiler = cc::Build::new().get_compiler();
    let compile = |name: &str, arguments: &[&str]| {
        let mut command = compiler.to_command();
        command.args(["-O2", "-Wall", "-Wextra", "-Werror", "-pthread"]);
        command.args(arguments).arg("-o");
        command.arg(Path::new(&out).join(name));
        let status = command.status().expect("the C compiler runs");
        assert!(status.success(), "{command:?}: {status}");
    };
    // The thread's own place is read in a signal handler, where no storage may be made for it. The
    // calls refused under their names alone are not the compiler's own functions of those names.
    let library = [
        "-shared",
        "-fPIC",
        "-ftls-model=initial-exec",
        "-fno-builtin",
        "c/shim.c",
        "c/refused.c",
        "-ldl",
    ];
    compile("shim.so", &library);
    compile("probe", &["c/probe.c"]);
}

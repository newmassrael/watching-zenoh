// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
//
//! The tick rate a `FreeRTOSConfig.h` states, read by the C compiler that builds the kernel with
//! it. Compiled into `build.rs`, and into `tests/tick_rate.rs`, which reads configs of other rates.

use std::fs;
use std::path::Path;

/// `configTICK_RATE_HZ` of the `FreeRTOSConfig.h` in `config`: `probe` (`tick_rate_probe.c`)
/// compiled to assembly in `out_dir` by `compiler`, and the number it wrote there. An error for a
/// config that does not compile, and for a rate no clock runs at.
pub fn read(
    compiler: &cc::Tool,
    probe: &Path,
    config: &Path,
    out_dir: &Path,
) -> Result<u32, String> {
    let assembly = out_dir.join("tick_rate_probe.s");
    let status = compiler
        .to_command()
        .arg("-S")
        .arg("-I")
        .arg(config)
        .arg("-o")
        .arg(&assembly)
        .arg(probe)
        .status()
        .map_err(|err| format!("the C compiler did not run: {err}"))?;
    if !status.success() {
        return Err(format!(
            "configTICK_RATE_HZ of {}/FreeRTOSConfig.h did not compile to a constant ({status})",
            config.display()
        ));
    }
    let text = fs::read_to_string(&assembly)
        .map_err(|err| format!("{} was not read: {err}", assembly.display()))?;
    let stated = text
        .split_once("wz_tick_rate_hz=")
        .and_then(|(_, rest)| rest.split_once(';'))
        .map(|(rate, _)| rate)
        .ok_or_else(|| format!("{} states no tick rate", assembly.display()))?;
    match stated.parse::<u32>() {
        Ok(rate) if rate > 0 => Ok(rate),
        _ => Err(format!(
            "configTICK_RATE_HZ of {}/FreeRTOSConfig.h is {stated}: a tick rate is 1 to {}",
            config.display(),
            u32::MAX
        )),
    }
}

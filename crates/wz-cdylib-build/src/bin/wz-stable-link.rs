// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! `wz-stable-link`: the link of a DLL whose bytes name no directory of the build. rustc runs it in
//! the place of `rust-lld` (the target's `linker`, flavor `lld-link`), and it runs `rust-lld`, which
//! rustc's search path for the linker holds, in a place of its own where each directory of the link
//! stands under its token. Why, and the rules it links by: `wz_cdylib_build::stable_link`.

#[cfg(test)]
use wz_test_panics as _;

use std::error::Error;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode};

use wz_cdylib_build::stable_link::{
    expand_args, link_place, link_roots, linker_args, pdb_source_arg, response_file,
    rustc_link_dir, search_roots, stable_args, Host, Root, LINK_ROOTS_ENV, RESPONSE_FILE,
    RUSTC_LINK_TOKEN,
};

fn main() -> ExitCode {
    match link() {
        Ok(code) => code,
        Err(why) => {
            eprintln!("wz-stable-link: {why}");
            ExitCode::FAILURE
        }
    }
}

fn link() -> Result<ExitCode, Box<dyn Error>> {
    let mut args = std::env::args_os()
        .skip(1)
        .map(|arg| {
            arg.into_string()
                .map_err(|arg| format!("the argument {} is no text", arg.to_string_lossy()))
        })
        .collect::<Result<Vec<String>, String>>()?;
    if args.first().map(String::as_str) == Some("-flavor") {
        match args.get(1).map(String::as_str) {
            Some("link") => {
                args.drain(..2);
            }
            other => {
                return Err(format!(
                    "links as lld-link alone, not as {}",
                    other.unwrap_or("nothing")
                )
                .into())
            }
        }
    }
    let host = Host::running();
    let args = expand_args(&args, |path| {
        fs::read(path).map_err(|err| format!("{path}: {err}"))
    })?;
    let rule = std::env::var(LINK_ROOTS_ENV)
        .map_err(|_| format!("{LINK_ROOTS_ENV} names no argument file of the packaging rule"))?;
    let text = fs::read_to_string(&rule).map_err(|err| format!("{rule}: {err}"))?;
    let mut roots = link_roots(&text, |path| Path::new(path).is_dir())?;
    if let Some(dir) = rustc_link_dir(&args, host)? {
        roots.push(Root {
            token: RUSTC_LINK_TOKEN.into(),
            path: dir,
        });
    }
    let search = search_roots(&args, &roots, host)?;
    roots.extend(search);
    let mut stable = stable_args(&args, &roots, host)?;
    stable.push(pdb_source_arg());
    let rsp = response_file(&stable)?;

    // The place is named by no argument of the link, which reads every path through the tokens,
    // and lies outside every directory of the build (`link_place`).
    let temp = std::env::temp_dir();
    let temp = temp.to_str().ok_or_else(|| {
        format!(
            "the temporary files {} are named by no text",
            temp.display()
        )
    })?;
    let place = PathBuf::from(link_place(temp, std::process::id(), &roots, host)?);
    if fs::symlink_metadata(&place).is_ok() {
        clear(&place, &roots)?;
    }
    fs::create_dir(&place)?;
    let status = stand(&place, &roots, &rsp).and_then(|()| {
        Command::new("rust-lld")
            .args(linker_args())
            .current_dir(&place)
            .status()
            .map_err(|err| io::Error::new(err.kind(), format!("rust-lld: {err}")))
    });
    let cleared = clear(&place, &roots);
    let status = status?;
    cleared?;
    Ok(match status.code() {
        Some(0) => ExitCode::SUCCESS,
        Some(code) => ExitCode::from(u8::try_from(code).unwrap_or(1).max(1)),
        None => ExitCode::FAILURE,
    })
}

/// Each root's directory linked under its token in `place`, and the response file written there.
fn stand(place: &Path, roots: &[Root], rsp: &str) -> io::Result<()> {
    for root in roots {
        dir_link(&place.join(&root.token), Path::new(&root.path))?;
    }
    fs::write(place.join(RESPONSE_FILE), rsp)
}

/// The place taken away: each link removed as a link, never followed, then what is left.
fn clear(place: &Path, roots: &[Root]) -> io::Result<()> {
    for root in roots {
        match remove_dir_link(&place.join(&root.token)) {
            Err(err) if err.kind() != io::ErrorKind::NotFound => return Err(err),
            _ => {}
        }
    }
    fs::remove_dir_all(place)
}

#[cfg(unix)]
fn dir_link(link: &Path, target: &Path) -> io::Result<()> {
    std::os::unix::fs::symlink(target, link)
}

#[cfg(unix)]
fn remove_dir_link(link: &Path) -> io::Result<()> {
    fs::remove_file(link)
}

/// A directory junction, which needs no privilege a symbolic link would: the directory made, then
/// its reparse point set to `target` (`wz_cdylib_build::stable_link::mount_point_reparse_data`).
#[cfg(windows)]
fn dir_link(link: &Path, target: &Path) -> io::Result<()> {
    use std::os::windows::ffi::OsStrExt;
    use std::os::windows::fs::OpenOptionsExt;
    use std::os::windows::io::AsRawHandle;

    const FILE_FLAG_OPEN_REPARSE_POINT: u32 = 0x0020_0000;
    const FILE_FLAG_BACKUP_SEMANTICS: u32 = 0x0200_0000;
    const FSCTL_SET_REPARSE_POINT: u32 = 0x0009_00A4;

    let wide: Vec<u16> = target.as_os_str().encode_wide().collect();
    let data = wz_cdylib_build::stable_link::mount_point_reparse_data(&wide)
        .map_err(|err| io::Error::new(io::ErrorKind::InvalidInput, err))?;
    let size = u32::try_from(data.len()).expect("a reparse buffer is held under 16 KiB");
    fs::create_dir(link)?;
    let made = fs::OpenOptions::new()
        .write(true)
        .custom_flags(FILE_FLAG_OPEN_REPARSE_POINT | FILE_FLAG_BACKUP_SEMANTICS)
        .open(link)
        .and_then(|dir| {
            let mut returned = 0u32;
            // SAFETY: the handle is the open directory's, the input is `size` initialised bytes that
            // outlive the call, no output buffer is given, and the call is synchronous.
            let ok = unsafe {
                DeviceIoControl(
                    dir.as_raw_handle(),
                    FSCTL_SET_REPARSE_POINT,
                    data.as_ptr().cast(),
                    size,
                    std::ptr::null_mut(),
                    0,
                    &mut returned,
                    std::ptr::null_mut(),
                )
            };
            if ok == 0 {
                Err(io::Error::last_os_error())
            } else {
                Ok(())
            }
        });
    if made.is_err() {
        let _ = fs::remove_dir(link);
    }
    made
}

/// A junction is removed as the directory it is, which leaves its target alone.
#[cfg(windows)]
fn remove_dir_link(link: &Path) -> io::Result<()> {
    fs::remove_dir(link)
}

#[cfg(windows)]
#[link(name = "kernel32")]
extern "system" {
    fn DeviceIoControl(
        device: *mut std::ffi::c_void,
        code: u32,
        input: *const std::ffi::c_void,
        input_size: u32,
        output: *mut std::ffi::c_void,
        output_size: u32,
        returned: *mut u32,
        overlapped: *mut std::ffi::c_void,
    ) -> i32;
}

#[cfg(not(any(unix, windows)))]
fn dir_link(_: &Path, _: &Path) -> io::Result<()> {
    Err(io::Error::new(
        io::ErrorKind::Unsupported,
        "this host links no directory",
    ))
}

#[cfg(not(any(unix, windows)))]
fn remove_dir_link(_: &Path) -> io::Result<()> {
    Err(io::Error::from(io::ErrorKind::NotFound))
}

// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The link of a DLL whose bytes name no directory of the build, which the program
//! `wz-stable-link` runs in the place of `rust-lld` (`src/bin/wz-stable-link.rs`).
//!
//! `lld-link` with `/Brepro` stamps the image with a hash of its own bytes, and those bytes hold
//! the symbols' identity, which is a hash of the whole PDB. The PDB records the linker's command
//! line, its working directory and the path of every object and library it read (the linker's
//! module, `S_ENVBLOCK`, and the module of each input). rustc hands the linker files of a
//! directory it makes for each link under a random name (the module definition file, its
//! `symbols.o`, the static libraries it unpacks from an rlib), so two links of one build differed
//! in those paths, and so in the PDB's identity, the debug directory's and the image's time stamp.
//!
//! The link names each directory it reads or writes by a token: every directory of the packaging
//! rule (an argument file of rustc's `--remap-path-prefix=FROM=TO` lines whose FROM is a directory)
//! and rustc's own directory of the link ([`RUSTC_LINK_TOKEN`]) stand in a place of their own as
//! links named by their token, the linker runs there with every path rewritten under its token
//! ([`stable_args`]), and `/pdbsourcepath` ([`PDB_SOURCE_ROOT`]) is what the PDB makes those
//! relative paths absolute against, and what it records as the working directory. A directory the
//! linker searches for libraries that no directory of the rule holds is the toolchain's, and stands
//! under a token of its own ([`search_roots`]). Any other path under no directory of the rule
//! refuses the link, by name: the PDB would hold it.

use std::fmt;

/// The program's name, which a build script reads as a linker that needs no SDK
/// ([`crate::links_without_sdk`]): it runs `rust-lld`.
pub const PROGRAM: &str = "wz-stable-link";

/// The variable that names the packaging rule's argument file to the link.
pub const LINK_ROOTS_ENV: &str = "WZ_LINK_ROOTS";

/// The token rustc's directory of the link stands under.
pub const RUSTC_LINK_TOKEN: &str = "_link";

/// What the PDB's paths are absolute against: a drive and a directory of none of the build's.
pub const PDB_SOURCE_ROOT: &str = "C:\\_";

/// The token a directory the linker searches for libraries stands under where no root holds it
/// ([`search_roots`]): this, then `_libpath2`, `_libpath3`, in the order the link names them.
pub const SEARCH_TOKEN: &str = "_libpath";

/// The response file the linker reads its arguments from, in the place it runs in.
pub const RESPONSE_FILE: &str = "link.rsp";

/// rustc's directory of a link: `rustc` and six letters or digits, made beside its output
/// (`rustc_codegen_ssa::back::link`, `TempDirBuilder::new().prefix("rustc")`).
const RUSTC_DIR_PREFIX: &str = "rustc";
const RUSTC_DIR_RANDOM: usize = 6;

/// Why a link cannot be made without a path of the build.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LinkError(pub String);

impl fmt::Display for LinkError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for LinkError {}

fn refused<T>(why: String) -> Result<T, LinkError> {
    Err(LinkError(why))
}

/// The path rules of the host the linker runs on.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Host {
    /// Drive letters, either separator, names compared without case.
    Windows,
    /// One root, `/` alone, names compared as they are.
    Unix,
}

impl Host {
    /// The host this program runs on.
    pub fn running() -> Host {
        if cfg!(windows) {
            Host::Windows
        } else {
            Host::Unix
        }
    }

    fn separator(self, c: char) -> bool {
        c == '/' || (self == Host::Windows && c == '\\')
    }

    /// Whether `path` names a place of the host whatever directory the linker runs in.
    pub fn is_absolute(self, path: &str) -> bool {
        match self {
            Host::Unix => path.starts_with('/'),
            Host::Windows => {
                let bytes = path.as_bytes();
                (bytes.len() >= 3
                    && bytes[0].is_ascii_alphabetic()
                    && bytes[1] == b':'
                    && self.separator(char::from(bytes[2])))
                    || path.starts_with(|c| self.separator(c))
            }
        }
    }

    fn same(self, a: &str, b: &str) -> bool {
        match self {
            Host::Unix => a == b,
            Host::Windows => a.eq_ignore_ascii_case(b),
        }
    }

    /// What follows `root` in `path` when `path` is `root` or lies under it, component by
    /// component: empty, or starting with the separator that followed the root's last component.
    pub fn under<'a>(self, path: &'a str, root: &str) -> Option<&'a str> {
        // A verbatim path (`\\?\C:\dir`) names what the path after its prefix names.
        let verbatim = |p: &'a str| match self {
            Host::Windows => p.strip_prefix(r"\\?\").unwrap_or(p),
            Host::Unix => p,
        };
        let path = verbatim(path);
        let root = match self {
            Host::Windows => root.strip_prefix(r"\\?\").unwrap_or(root),
            Host::Unix => root,
        };
        // The root of the file system is no directory of a build, and a relative path lies under
        // no absolute directory.
        if root.split(|c| self.separator(c)).all(|p| p.is_empty())
            || self.is_absolute(path) != self.is_absolute(root)
        {
            return None;
        }
        let mut rest = path;
        for part in root.split(|c| self.separator(c)).filter(|p| !p.is_empty()) {
            rest = rest.trim_start_matches(|c| self.separator(c));
            let end = rest.find(|c| self.separator(c)).unwrap_or(rest.len());
            if !self.same(&rest[..end], part) {
                return None;
            }
            rest = &rest[end..];
        }
        Some(rest)
    }
}

/// A directory the link names by a token.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Root {
    /// The one component it stands under.
    pub token: String,
    /// The directory, as the build's paths spell it.
    pub path: String,
}

fn is_token(token: &str) -> bool {
    token.len() > 1
        && token.starts_with('_')
        && token[1..]
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-')
}

/// Directories of the packaging rule's argument file `text` (rustc's `--remap-path-prefix=FROM=TO`,
/// one a line, split at the last `=` as rustc splits it), in its order: each map whose FROM is a
/// directory (`is_dir`) and whose TO is a token. A directory named twice keeps its first token; a
/// token of two directories and a line of another shape are refused.
pub fn link_roots(text: &str, is_dir: impl Fn(&str) -> bool) -> Result<Vec<Root>, LinkError> {
    const ARG: &str = "--remap-path-prefix=";
    let mut roots: Vec<Root> = Vec::new();
    for (number, line) in text.lines().enumerate() {
        let Some((from, to)) = line.strip_prefix(ARG).and_then(|map| map.rsplit_once('=')) else {
            return refused(format!(
                "line {} of the packaging rule's argument file is no {ARG}FROM=TO: {line:?}",
                number + 1
            ));
        };
        if !is_dir(from) || !is_token(to) || roots.iter().any(|root| root.path == from) {
            continue;
        }
        if let Some(other) = roots.iter().find(|root| root.token == to) {
            return refused(format!(
                "{to} stands for both {} and {from} in the packaging rule",
                other.path
            ));
        }
        roots.push(Root {
            token: to.to_string(),
            path: from.to_string(),
        });
    }
    Ok(roots)
}

/// The arguments of a response file rustc wrote for a link (`linker-arguments`): for a target like
/// MSVC's, UTF-16 with its byte order mark, one argument a line, each quoted, a quote inside
/// written `\"`. Bytes without the mark are read as UTF-8 in the same shape. A line of another
/// shape is refused.
pub fn rustc_response_args(bytes: &[u8]) -> Result<Vec<String>, LinkError> {
    let text = match bytes {
        [0xFF, 0xFE, rest @ ..] => {
            let (pairs, odd) = rest.as_chunks::<2>();
            if !odd.is_empty() {
                return refused("a response file of UTF-16 has an odd count of bytes".into());
            }
            let units: Vec<u16> = pairs.iter().copied().map(u16::from_le_bytes).collect();
            String::from_utf16(&units)
                .map_err(|_| LinkError("a response file is no UTF-16 text".into()))?
        }
        _ => String::from_utf8(bytes.to_vec())
            .map_err(|_| LinkError("a response file is no UTF-8 text".into()))?,
    };
    let mut args = Vec::new();
    for line in text.split('\n') {
        let line = line.strip_suffix('\r').unwrap_or(line);
        if line.is_empty() {
            continue;
        }
        let Some(inner) = line
            .strip_prefix('"')
            .and_then(|rest| rest.strip_suffix('"'))
        else {
            return refused(format!(
                "a line of a response file is no quoted argument: {line:?}"
            ));
        };
        args.push(inner.replace("\\\"", "\""));
    }
    Ok(args)
}

/// `args` with each response file (`@FILE`) replaced by the arguments it holds
/// ([`rustc_response_args`]), its bytes as `read` reads them.
pub fn expand_args(
    args: &[String],
    read: impl Fn(&str) -> Result<Vec<u8>, String>,
) -> Result<Vec<String>, LinkError> {
    let mut out = Vec::new();
    for arg in args {
        match arg.strip_prefix('@') {
            Some(path) => out.extend(rustc_response_args(&read(path).map_err(LinkError)?)?),
            None => out.push(arg.clone()),
        }
    }
    Ok(out)
}

/// Where the path of `arg` starts, or None when it holds none: an option (`/NAME` or `-NAME`,
/// the name letters, digits, `_`, `-` and `?`) has its value after the first `:`, past a leading
/// `@`; any other argument is an input, whole.
fn path_start(arg: &str) -> Option<usize> {
    let Some(body) = arg.strip_prefix(['/', '-']) else {
        return Some(0);
    };
    let name_end = body.find(':').unwrap_or(body.len());
    let named = !body[..name_end].is_empty()
        && body[..name_end]
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '-' | '?'));
    if !named {
        return Some(0);
    }
    if name_end == body.len() {
        return None;
    }
    let value = 1 + name_end + 1;
    Some(if arg[value..].starts_with('@') {
        value + 1
    } else {
        value
    })
}

/// The output rustc names first (`/OUT:`), the one its directory of the link is made beside.
pub fn rustc_output(args: &[String]) -> Result<&str, LinkError> {
    args.iter()
        .find_map(|arg| {
            let name = arg.get(..5)?;
            (name.eq_ignore_ascii_case("/OUT:") || name.eq_ignore_ascii_case("-OUT:"))
                .then(|| &arg[5..])
        })
        .ok_or_else(|| LinkError("the link names no output (/OUT:)".into()))
}

/// rustc's directory of this link (module doc): the directory beside rustc's output whose name is
/// `rustc` and six letters or digits, under which a path of `args` lies. None when no path does;
/// two such directories are refused.
pub fn rustc_link_dir(args: &[String], host: Host) -> Result<Option<String>, LinkError> {
    let output = rustc_output(args)?;
    let parent_end = output
        .rfind(|c| host.separator(c))
        .ok_or_else(|| LinkError(format!("the output {output} names no directory")))?;
    let parent = &output[..parent_end];
    let mut found: Option<String> = None;
    for arg in args {
        let Some(start) = path_start(arg) else {
            continue;
        };
        let Some(rest) = host.under(&arg[start..], parent) else {
            continue;
        };
        let rest = rest.trim_start_matches(|c| host.separator(c));
        let name = &rest[..rest.find(|c| host.separator(c)).unwrap_or(rest.len())];
        let random = name.strip_prefix(RUSTC_DIR_PREFIX).unwrap_or_default();
        if random.len() != RUSTC_DIR_RANDOM || !random.chars().all(|c| c.is_ascii_alphanumeric()) {
            continue;
        }
        let dir = format!("{parent}{}{name}", &output[parent_end..=parent_end]);
        match &found {
            Some(other) if !host.same(other, &dir) => {
                return refused(format!(
                    "the link reads two directories of rustc's: {other} and {dir}"
                ));
            }
            _ => found = Some(dir),
        }
    }
    Ok(found)
}

/// The directories the linker searches for libraries (`/LIBPATH:`) that lie under no root of
/// `roots`, each a root of its own under [`SEARCH_TOKEN`] (a number after it from the second), in
/// the order `args` names them, each once; one under another of them stands under that one. They
/// are the toolchain's, the ones the host's linker is handed (the Visual Studio installation and
/// the Windows SDK rustc names for an MSVC target, whichever the host has), so the link's own
/// arguments are their source and no list of installations is kept: the linker reads them where
/// they stand and the PDB names them by the token alone, no version or place of the host's
/// toolchain. A relative directory is the link's own and stays as it is. A root of `roots` that
/// holds a search token already is refused.
pub fn search_roots(args: &[String], roots: &[Root], host: Host) -> Result<Vec<Root>, LinkError> {
    let mut found: Vec<Root> = Vec::new();
    for arg in args {
        let Some(path) = arg
            .strip_prefix(['/', '-'])
            .and_then(|body| body.split_once(':'))
            .filter(|(name, _)| name.eq_ignore_ascii_case("LIBPATH"))
            .map(|(_, path)| path.trim_end_matches(|c| host.separator(c)))
        else {
            continue;
        };
        if !host.is_absolute(path)
            || roots
                .iter()
                .chain(&found)
                .any(|root| host.under(path, &root.path).is_some())
        {
            continue;
        }
        let token = match found.len() {
            0 => SEARCH_TOKEN.to_string(),
            n => format!("{SEARCH_TOKEN}{}", n + 1),
        };
        if let Some(root) = roots.iter().find(|root| root.token == token) {
            return refused(format!(
                "{token} stands for {} in the packaging rule, and for the directory {path} the \
                 linker searches",
                root.path
            ));
        }
        found.push(Root {
            token,
            path: path.to_string(),
        });
    }
    Ok(found)
}

/// `args` with the path of each under the directory of a root of `roots` (the deepest that holds
/// it) written under that root's token, the rest of the path as it was. An absolute path under no
/// root is refused, naming it.
pub fn stable_args(args: &[String], roots: &[Root], host: Host) -> Result<Vec<String>, LinkError> {
    let mut out = Vec::with_capacity(args.len());
    for arg in args {
        let Some(start) = path_start(arg) else {
            out.push(arg.clone());
            continue;
        };
        let path = &arg[start..];
        if !host.is_absolute(path) {
            out.push(arg.clone());
            continue;
        }
        let deepest = roots
            .iter()
            .filter_map(|root| host.under(path, &root.path).map(|rest| (root, rest)))
            .max_by_key(|(root, _)| {
                root.path
                    .split(|c| host.separator(c))
                    .filter(|p| !p.is_empty())
                    .count()
            });
        let Some((root, rest)) = deepest else {
            return refused(format!(
                "the link names {path} ({arg}), under no directory of the packaging rule"
            ));
        };
        out.push(format!("{}{}{rest}", &arg[..start], root.token));
    }
    Ok(out)
}

/// A response file of `args` the linker reads with `--rsp-quoting=posix`: one argument a line,
/// each backslash, quote and blank escaped by a backslash. An argument holding a line break is
/// refused.
pub fn response_file(args: &[String]) -> Result<String, LinkError> {
    let mut text = String::new();
    for arg in args {
        if arg.contains(['\n', '\r']) {
            return refused(format!(
                "the argument {arg:?} holds a line break, which a response file cannot carry"
            ));
        }
        for c in arg.chars() {
            if matches!(c, '\\' | '"' | '\'' | ' ' | '\t') {
                text.push('\\');
            }
            text.push(c);
        }
        text.push('\n');
    }
    Ok(text)
}

/// The arguments the linker is run with, in the place the link stands in: the flavor, environment
/// variables ignored (`LINK`, `_LINK_` and `LIB` would add to what the link reads), and the
/// response file, which holds the link's own arguments and `/pdbsourcepath` last.
pub fn linker_args() -> Vec<String> {
    vec![
        "-flavor".into(),
        "link".into(),
        "/lldignoreenv".into(),
        "--rsp-quoting=posix".into(),
        format!("@{RESPONSE_FILE}"),
    ]
}

/// The place the link stands in: `wz-link-<id>` in `temp`, the host's directory of temporary
/// files, `id` the program's process. It lies in no directory of `roots`, so the links stood there
/// lie in no directory the build reads or walks, and a link cut short, which cannot clear them,
/// leaves none that a walk of the build's tree follows back into the tree. The bytes of the link
/// name no place (`/pdbsourcepath`, [`PDB_SOURCE_ROOT`]). A `temp` under a root is refused, by
/// name.
pub fn link_place(temp: &str, id: u32, roots: &[Root], host: Host) -> Result<String, LinkError> {
    if let Some(root) = roots
        .iter()
        .find(|root| host.under(temp, &root.path).is_some())
    {
        return refused(format!(
            "the temporary files {temp} lie in {} ({}), so the links the link stands there would \
             lead a walk of the build back into it",
            root.path, root.token
        ));
    }
    let separator = match host {
        Host::Windows => '\\',
        Host::Unix => '/',
    };
    let temp = temp.trim_end_matches(|c| host.separator(c));
    Ok(format!("{temp}{separator}wz-link-{id}"))
}

/// The argument that has the PDB's relative paths absolute against [`PDB_SOURCE_ROOT`].
pub fn pdb_source_arg() -> String {
    format!("/pdbsourcepath:{PDB_SOURCE_ROOT}")
}

/// The reparse data of a directory junction to `target` (`FSCTL_SET_REPARSE_POINT`'s buffer of
/// `IO_REPARSE_TAG_MOUNT_POINT`), `target` in UTF-16: a path with a drive (`C:\dir`, either
/// separator, `\\?\` before it or not). A path of another kind is refused: a junction names a
/// local volume's directory.
pub fn mount_point_reparse_data(target: &[u16]) -> Result<Vec<u8>, LinkError> {
    const TAG: u32 = 0xA000_0003;
    const MAX_DATA: usize = 16 * 1024 - 8;
    let unit = |c: char| c as u16;
    let mut print: Vec<u16> = target
        .iter()
        .map(|&c| if c == unit('/') { unit('\\') } else { c })
        .collect();
    let verbatim: Vec<u16> = "\\\\?\\".encode_utf16().collect();
    if print.starts_with(&verbatim) {
        print.drain(..verbatim.len());
    }
    let drive = print.len() >= 3
        && u8::try_from(print[0]).is_ok_and(|c| c.is_ascii_alphabetic())
        && print[1] == unit(':')
        && print[2] == unit('\\');
    if !drive {
        return refused(format!(
            "{} is no path with a drive, which a junction names",
            String::from_utf16_lossy(target)
        ));
    }
    while print.len() > 3 && print.last() == Some(&unit('\\')) {
        print.pop();
    }
    let substitute: Vec<u16> = "\\??\\"
        .encode_utf16()
        .chain(print.iter().copied())
        .collect();
    let (sub_bytes, print_bytes) = (substitute.len() * 2, print.len() * 2);
    let data = 8 + sub_bytes + 2 + print_bytes + 2;
    if data > MAX_DATA {
        return refused(format!(
            "{} is too long for a junction",
            String::from_utf16_lossy(target)
        ));
    }
    let field = |n: usize| u16::try_from(n).expect("held under MAX_DATA").to_le_bytes();
    let mut buffer = Vec::with_capacity(8 + data);
    buffer.extend_from_slice(&TAG.to_le_bytes());
    buffer.extend_from_slice(&field(data));
    buffer.extend_from_slice(&[0, 0]);
    buffer.extend_from_slice(&field(0));
    buffer.extend_from_slice(&field(sub_bytes));
    buffer.extend_from_slice(&field(sub_bytes + 2));
    buffer.extend_from_slice(&field(print_bytes));
    for name in [&substitute, &print] {
        for c in name.iter().copied().chain([0]) {
            buffer.extend_from_slice(&c.to_le_bytes());
        }
    }
    Ok(buffer)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn strings(args: &[&str]) -> Vec<String> {
        args.iter().map(|arg| arg.to_string()).collect()
    }

    fn root(token: &str, path: &str) -> Root {
        Root {
            token: token.into(),
            path: path.into(),
        }
    }

    /// Turned red by a search directory of the rule's taken as a root of its own, one named twice
    /// (by a case or a trailing separator apart) given two tokens, an input or a relative directory
    /// taken, or a token of the rule handed out again (`search_roots`).
    #[test]
    fn a_search_directory_under_no_root_stands_under_a_token_of_its_own() {
        let roots = [
            root("_workspace", "C:\\w"),
            root("_target", "C:\\w\\target"),
        ];
        let args = strings(&[
            "/LIBPATH:C:\\VS\\18\\VC\\atlmfc\\lib\\x64",
            "/OUT:C:\\w\\target\\wz.dll",
            "/LIBPATH:C:\\w\\target\\deps",
            "-libpath:c:\\vs\\18\\vc\\ATLMFC\\lib\\x64\\",
            "/LIBPATH:C:\\VS\\18\\VC\\atlmfc\\lib\\x64\\sub",
            "/LIBPATH:C:\\Kits\\10\\Lib\\um\\x64",
            "/LIBPATH:relative",
            "C:\\stray\\one.lib",
        ]);
        let found = search_roots(&args, &roots, Host::Windows).unwrap();
        assert_eq!(
            found,
            [
                root("_libpath", "C:\\VS\\18\\VC\\atlmfc\\lib\\x64"),
                root("_libpath2", "C:\\Kits\\10\\Lib\\um\\x64"),
            ]
        );
        let all: Vec<Root> = roots.iter().cloned().chain(found).collect();
        assert_eq!(
            stable_args(&args[..1], &all, Host::Windows).unwrap(),
            strings(&["/LIBPATH:_libpath"])
        );
        assert_eq!(
            stable_args(&args[4..5], &all, Host::Windows).unwrap(),
            strings(&["/LIBPATH:_libpath\\sub"])
        );
        assert!(
            stable_args(&args[7..], &all, Host::Windows).is_err(),
            "an input stays refused"
        );
        let taken = [root("_libpath", "C:\\w")];
        assert!(search_roots(&args[..1], &taken, Host::Windows).is_err());
    }

    /// Turned red by a place in a directory of the link (`link_place`'s refusal), one named by
    /// another number than the process's, or a separator doubled after the temporary files.
    #[test]
    fn the_place_lies_in_the_temporary_files_and_in_no_root() {
        let roots = [
            root("_workspace", "C:\\w"),
            root("_target", "C:\\w\\target"),
        ];
        assert_eq!(
            link_place("C:\\Temp\\", 7, &roots, Host::Windows),
            Ok("C:\\Temp\\wz-link-7".into())
        );
        assert_eq!(
            link_place("/tmp", 7, &[root("_workspace", "/w")], Host::Unix),
            Ok("/tmp/wz-link-7".into())
        );
        for temp in ["C:\\w\\target\\tmp", "c:/W/tmp", "C:\\w"] {
            assert!(
                link_place(temp, 7, &roots, Host::Windows).is_err(),
                "{temp} lies in a root"
            );
        }
        assert!(link_place("/w/tmp", 7, &[root("_workspace", "/w")], Host::Unix).is_err());
    }

    /// Turned red by a reader that takes a file's map, a map to a path rather than a token, the
    /// second token of one directory, or splits a map at its first `=`.
    #[test]
    fn the_roots_are_the_rules_directories_by_their_tokens() {
        let text = "--remap-path-prefix=/w=_checkout\n\
                    --remap-path-prefix=/w/target=_target\n\
                    --remap-path-prefix=/w/crates/a/src/lib.rs=_0123456789ab\n\
                    --remap-path-prefix=/w/t=x=_target2\n\
                    --remap-path-prefix=/w/target=_artifacts\n\
                    --remap-path-prefix=/h=/abs\n";
        let dirs = ["/w", "/w/target", "/w/t=x", "/h"];
        assert_eq!(
            link_roots(text, |p| dirs.contains(&p)).unwrap(),
            [
                root("_checkout", "/w"),
                root("_target", "/w/target"),
                root("_target2", "/w/t=x"),
            ]
        );
    }

    /// Turned red by a reader that keeps the last directory of a token or reads a line of another
    /// shape as nothing.
    #[test]
    fn a_token_of_two_directories_and_a_stray_line_are_refused() {
        let twice = "--remap-path-prefix=/a=_target\n--remap-path-prefix=/b=_target\n";
        assert!(link_roots(twice, |_| true)
            .unwrap_err()
            .0
            .contains("both /a and /b"));
        assert!(link_roots("-Copt-level=3\n", |_| true).is_err());
        assert!(link_roots("--remap-path-prefix=/a\n", |_| true).is_err());
        assert!(link_roots("", |_| true).unwrap().is_empty());
    }

    /// The file rustc writes for a target like MSVC's, read back. Turned red by a reader that keeps
    /// the quotes, the byte order mark or the escaped quote's backslash.
    #[test]
    fn rustc_response_files_are_read_back() {
        let text = "\"/OUT:C:\\t\\a.dll\"\n\"/X:say \\\"hi\\\"\"\n";
        let mut bytes = vec![0xFF, 0xFE];
        for unit in text.encode_utf16() {
            bytes.extend_from_slice(&unit.to_le_bytes());
        }
        let expected = strings(&["/OUT:C:\\t\\a.dll", "/X:say \"hi\""]);
        assert_eq!(rustc_response_args(&bytes).unwrap(), expected);
        assert_eq!(rustc_response_args(text.as_bytes()).unwrap(), expected);
        assert!(rustc_response_args(b"/OUT:a.dll\n").is_err());
        assert!(rustc_response_args(&[0xFF, 0xFE, 0x41]).is_err());
    }

    /// Turned red by an expansion that keeps the `@FILE` or drops the arguments around it.
    #[test]
    fn a_response_file_is_expanded_in_its_place() {
        let read = |path: &str| -> Result<Vec<u8>, String> {
            match path {
                "/t/args" => Ok(b"\"/DLL\"\n\"/NOLOGO\"\n".to_vec()),
                other => Err(format!("{other}: no such file")),
            }
        };
        assert_eq!(
            expand_args(&strings(&["/A", "@/t/args", "/B"]), read).unwrap(),
            strings(&["/A", "/DLL", "/NOLOGO", "/B"])
        );
        assert!(expand_args(&strings(&["@/t/none"]), read)
            .unwrap_err()
            .0
            .contains("no such file"));
    }

    const UNIX_LINK: [&str; 7] = [
        "/NOLOGO",
        "/home/u/w/target/t/deps/rustcAb12Cd/symbols.o",
        "/home/u/w/target/t/deps/lib.o",
        "/LIBPATH:/home/u/.rustup/sysroot/lib",
        "/OUT:/home/u/w/target/t/deps/wz.dll",
        "/DEF:/home/u/w/target/t/deps/rustcAb12Cd/lib.def",
        "/order:@/home/u/w/target/t/order.txt",
    ];

    /// The directory rustc made beside its output, found by the paths under it. Turned red by a
    /// finder that takes another directory beside the output, one of another name, or the output
    /// named after rustc's own.
    #[test]
    fn rustcs_directory_of_the_link_is_the_one_beside_its_output() {
        let args = strings(&UNIX_LINK);
        assert_eq!(
            rustc_link_dir(&args, Host::Unix).unwrap().as_deref(),
            Some("/home/u/w/target/t/deps/rustcAb12Cd")
        );
        let mut later = args.clone();
        later.push("/OUT:/elsewhere/rustcZZZZZZ.dll".into());
        assert_eq!(
            rustc_link_dir(&later, Host::Unix).unwrap(),
            rustc_link_dir(&args, Host::Unix).unwrap()
        );
        let none = strings(&[
            "/OUT:/t/deps/a.dll",
            "/t/deps/rustc-x/a.o",
            "/t/deps/rustcABCDEFG/a.o",
        ]);
        assert_eq!(rustc_link_dir(&none, Host::Unix).unwrap(), None);
        let two = strings(&[
            "/OUT:/t/deps/a.dll",
            "/t/deps/rustcAAAAAA/a.o",
            "/t/deps/rustcBBBBBB/b.o",
        ]);
        assert!(rustc_link_dir(&two, Host::Unix).is_err());
        assert!(rustc_link_dir(&strings(&["/DLL"]), Host::Unix).is_err());
        let windows = strings(&[
            "/OUT:C:\\t\\deps\\a.dll",
            "c:\\T\\deps\\rustcAb12Cd\\symbols.o",
        ]);
        assert_eq!(
            rustc_link_dir(&windows, Host::Windows).unwrap().as_deref(),
            Some("C:\\t\\deps\\rustcAb12Cd")
        );
    }

    /// Every path of the link under its deepest root, options and inputs alike, what holds no
    /// path as it was. Turned red by a rewrite that takes the shallower root, rewrites an option's
    /// name, misses a value behind `@`, or reads a Unix input as an option.
    #[test]
    fn the_links_paths_stand_under_their_tokens() {
        let roots = [
            root("_checkout", "/home/u/w"),
            root("_target", "/home/u/w/target/"),
            root("_sysroot", "/home/u/.rustup/sysroot"),
            root(RUSTC_LINK_TOKEN, "/home/u/w/target/t/deps/rustcAb12Cd"),
        ];
        assert_eq!(
            stable_args(&strings(&UNIX_LINK), &roots, Host::Unix).unwrap(),
            strings(&[
                "/NOLOGO",
                "_link/symbols.o",
                "_target/t/deps/lib.o",
                "/LIBPATH:_sysroot/lib",
                "/OUT:_target/t/deps/wz.dll",
                "/DEF:_link/lib.def",
                "/order:@_target/t/order.txt",
            ])
        );
        assert_eq!(
            stable_args(&strings(&["/LIBPATH:/home/u/w"]), &roots, Host::Unix).unwrap(),
            strings(&["/LIBPATH:_checkout"])
        );
        let windows = [
            root("_target", "C:\\w\\target"),
            root("_sysroot", r"\\?\D:/r"),
        ];
        assert_eq!(
            stable_args(
                &strings(&[
                    r"\\?\c:\W\Target\a.o",
                    "/NATVIS:D:\\r\\etc\\x.natvis",
                    "/EXPORT:z_open",
                    "kernel32.lib"
                ]),
                &windows,
                Host::Windows
            )
            .unwrap(),
            strings(&[
                "_target\\a.o",
                "/NATVIS:_sysroot\\etc\\x.natvis",
                "/EXPORT:z_open",
                "kernel32.lib"
            ])
        );
    }

    /// Turned red by a rewrite that lets a path of the build through, takes a sibling sharing a
    /// stem for a root, or takes the file system's root for one.
    #[test]
    fn a_path_under_no_root_is_refused() {
        let roots = [root("_target", "/srv/tree")];
        for arg in ["/srv/tree-out/a.o", "/OUT:/tmp/a.dll", "/srv/a.o"] {
            let err = stable_args(&strings(&[arg]), &roots, Host::Unix).unwrap_err();
            assert!(err.0.contains("under no directory"), "{arg}: {err}");
        }
        assert!(stable_args(&strings(&["/a/b.o"]), &[root("_x", "/")], Host::Unix).is_err());
        let err = stable_args(&strings(&["/OUT:C:\\t\\a.dll"]), &[], Host::Windows).unwrap_err();
        assert!(err.0.contains("C:\\t\\a.dll"), "{err}");
    }

    /// Turned red by a quoting the GNU reading of a response file splits or unescapes otherwise.
    #[test]
    fn the_response_file_quotes_what_its_reading_would_split() {
        assert_eq!(
            response_file(&strings(&["/OUT:_t\\a b.dll", "/X:\"q\"'s"])).unwrap(),
            "/OUT:_t\\\\a\\ b.dll\n/X:\\\"q\\\"\\'s\n"
        );
        assert!(response_file(&strings(&["a\nb"])).is_err());
        assert_eq!(
            linker_args(),
            [
                "-flavor",
                "link",
                "/lldignoreenv",
                "--rsp-quoting=posix",
                "@link.rsp"
            ]
        );
        assert_eq!(pdb_source_arg(), "/pdbsourcepath:C:\\_");
    }

    /// The buffer `FSCTL_SET_REPARSE_POINT` takes for a junction, laid out field by field. Turned
    /// red by a buffer whose lengths count characters, that leaves out the NT prefix or a name's
    /// terminator, or keeps a trailing separator.
    #[test]
    fn a_junctions_reparse_data_is_the_mount_points() {
        let wide = |s: &str| s.encode_utf16().collect::<Vec<u16>>();
        let data = mount_point_reparse_data(&wide("C:/t/")).unwrap();
        let mut expected = vec![0x03, 0x00, 0x00, 0xA0];
        let (sub, print) = (wide("\\??\\C:\\t"), wide("C:\\t"));
        let length = 8 + sub.len() * 2 + 2 + print.len() * 2 + 2;
        // ReparseDataLength, Reserved, then the offsets and lengths of the two names, in bytes.
        for field in [
            length,
            0,
            0,
            sub.len() * 2,
            sub.len() * 2 + 2,
            print.len() * 2,
        ] {
            expected.extend_from_slice(&(field as u16).to_le_bytes());
        }
        for c in sub.iter().chain(&[0]).chain(&print).chain(&[0]) {
            expected.extend_from_slice(&c.to_le_bytes());
        }
        assert_eq!(data, expected);
        assert_eq!(
            mount_point_reparse_data(&wide("\\\\?\\C:\\t")).unwrap(),
            data
        );
        assert!(mount_point_reparse_data(&wide("\\\\server\\share")).is_err());
        assert!(mount_point_reparse_data(&wide("t\\x")).is_err());
    }
}

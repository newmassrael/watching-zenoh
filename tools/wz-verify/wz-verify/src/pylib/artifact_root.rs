// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! Where a product of this checkout is: the port of `scripts/lib/artifact_root.py`.
//!
//! A product of the tree path `<rel>` is at `<checkout>/<rel>` when `WZ_ARTIFACT_ROOT` is
//! unset or empty, and at `$WZ_ARTIFACT_ROOT/<rel>` when it is set; `scripts/lib/artifact-root.sh`
//! states the rule. A gate that reads a product (an oracle, a cdylib, a build directory) asks
//! [`artifact`]; a gate that reads source keeps reading the corpus.
//!
//! The Python takes the environment as a dict (`None` for the process's own); here it is the
//! variable's value, none when unset, and [`env_value`] reads the process's own. The checkout
//! is the caller's (`Context::root`), where the Python's is the one its file sits in.
//!
//! Differences:
//! 1. A path is built and printed as `pathlib` writes it (`.` and empty components dropped, a
//!    trailing `/` dropped, two leading slashes kept), from text: a value that is not UTF-8 is
//!    read with its invalid bytes replaced, where Python keeps them as surrogates.

use std::path::{Path, PathBuf};

use wz_corpus::{py, Tracer};

/// The variable the rule reads.
pub const ENV: &str = "WZ_ARTIFACT_ROOT";

/// The value of [`ENV`] in this process's environment, read through `tracer`; none when unset.
pub fn env_value(tracer: &Tracer) -> Option<String> {
    tracer
        .var_os(ENV)
        .map(|value| value.to_string_lossy().into_owned())
}

/// The directory products are under: the root when `value` is set and not empty, else the
/// checkout. A relative root is refused.
pub fn artifact_root(value: Option<&str>, checkout: &Path) -> Result<PathBuf, String> {
    let value = value.unwrap_or("");
    if value.is_empty() {
        return Ok(checkout.to_path_buf());
    }
    if !value.starts_with('/') {
        return Err(format!(
            "{ENV} must be an absolute path, got {}",
            py::py_repr_str(value)
        ));
    }
    Ok(PathBuf::from(py::normpath(value)))
}

/// The product location of the tree path `rel` (relative to the checkout). An absolute `rel`
/// is refused.
pub fn artifact(rel: &str, value: Option<&str>, checkout: &Path) -> Result<PathBuf, String> {
    let rel = pure_path(rel);
    if rel.starts_with('/') {
        return Err(format!(
            "a tree path is relative to the checkout, got {}",
            py::py_repr_str(&rel)
        ));
    }
    let root = artifact_root(value, checkout)?;
    Ok(PathBuf::from(pure_join(&root.to_string_lossy(), &rel)))
}

/// The product location of the path `path` (made absolute against the working directory, read
/// through `tracer`); one outside the checkout is unchanged.
pub fn artifact_dir(
    tracer: &Tracer,
    path: &str,
    value: Option<&str>,
    checkout: &Path,
) -> Result<PathBuf, String> {
    let path = py::normpath(&absolute(tracer, path)?);
    let given = checkout.to_string_lossy();
    for base in [pure_path(&given), py::normpath(&absolute(tracer, &given)?)] {
        if let Some(rel) = relative_to(&path, &base) {
            return artifact(&rel, value, checkout);
        }
    }
    Ok(PathBuf::from(pure_path(&path)))
}

/// `os.path.abspath` without the normalisation: `path` joined to the working directory when
/// it is relative.
fn absolute(tracer: &Tracer, path: &str) -> Result<String, String> {
    if path.starts_with('/') {
        return Ok(path.to_string());
    }
    let cwd = tracer
        .current_dir()
        .map_err(|e| format!("the working directory: {e}"))?;
    Ok(py::join(&cwd.to_string_lossy(), path))
}

/// A path as `pathlib` parses it: its root (`/`, `//` or none) and its parts, without the
/// empty and the `.` ones.
fn parse(path: &str) -> (&str, Vec<&str>) {
    let (root, rest) = if path.starts_with("//") && !path.starts_with("///") {
        ("//", &path[2..])
    } else if path.starts_with('/') {
        ("/", path.trim_start_matches('/'))
    } else {
        ("", path)
    };
    let parts = rest
        .split('/')
        .filter(|part| !part.is_empty() && *part != ".")
        .collect();
    (root, parts)
}

fn render(root: &str, parts: &[&str]) -> String {
    if root.is_empty() && parts.is_empty() {
        return ".".to_string();
    }
    format!("{root}{}", parts.join("/"))
}

/// `str(PurePosixPath(path))`.
pub fn pure_path(path: &str) -> String {
    let (root, parts) = parse(path);
    render(root, &parts)
}

/// `str(PurePosixPath(a) / b)`.
pub fn pure_join(a: &str, b: &str) -> String {
    let (root_b, parts_b) = parse(b);
    if !root_b.is_empty() {
        return render(root_b, &parts_b);
    }
    let (root, mut parts) = parse(a);
    parts.extend(parts_b);
    render(root, &parts)
}

/// `str(PurePosixPath(path).relative_to(base))`; none where `relative_to` raises.
fn relative_to(path: &str, base: &str) -> Option<String> {
    let (root, parts) = parse(path);
    let (base_root, base_parts) = parse(base);
    if root != base_root || !parts.starts_with(&base_parts) {
        return None;
    }
    Some(render("", &parts[base_parts.len()..]))
}

#[cfg(test)]
mod tests {
    use super::{artifact, artifact_root, pure_join, pure_path, ENV};
    use std::path::{Path, PathBuf};
    use wz_corpus::Tracer;

    fn artifact_dir(path: &str, value: Option<&str>, checkout: &Path) -> Result<PathBuf, String> {
        super::artifact_dir(&Tracer::default(), path, value, checkout)
    }

    const TREE: &str = "/tmp/artifact-root-selftest/tree";
    const ROOT: &str = "/tmp/artifact-root-selftest/out";

    fn tree() -> &'static Path {
        Path::new(TREE)
    }

    #[test]
    fn artifact_root_is_the_checkout_unless_set() {
        assert_eq!(artifact_root(None, tree()).unwrap(), tree());
        assert_eq!(artifact_root(Some(""), tree()).unwrap(), tree());
        assert_eq!(artifact_root(Some(ROOT), tree()).unwrap(), Path::new(ROOT));
        assert_eq!(
            artifact_root(Some("/a//b/./c/../d/"), tree()).unwrap(),
            Path::new("/a/b/d")
        );
    }

    #[test]
    fn artifact_root_mirrors_the_tree_path_under_a_set_root() {
        assert_eq!(
            artifact("target/zenohd", None, tree()).unwrap(),
            Path::new(TREE).join("target/zenohd")
        );
        assert_eq!(
            artifact("target/zenohd", Some(ROOT), tree()).unwrap(),
            Path::new(ROOT).join("target/zenohd")
        );
        assert_eq!(artifact(".", Some(ROOT), tree()).unwrap(), Path::new(ROOT));
        assert_eq!(
            artifact("./target//doc/", None, tree()).unwrap(),
            Path::new(TREE).join("target/doc")
        );
    }

    #[test]
    fn artifact_root_relocates_an_absolute_path_only_inside_the_checkout() {
        let inside = format!("{TREE}/crates/target");
        assert_eq!(
            artifact_dir(&inside, Some(ROOT), tree()).unwrap(),
            Path::new(ROOT).join("crates/target")
        );
        assert_eq!(
            artifact_dir("/etc", Some(ROOT), tree()).unwrap(),
            PathBuf::from("/etc")
        );
        assert_eq!(
            artifact_dir(TREE, Some(ROOT), tree()).unwrap(),
            Path::new(ROOT)
        );
        assert_eq!(
            artifact_dir(&format!("{TREE}/a/../b"), None, tree()).unwrap(),
            Path::new(TREE).join("b")
        );
        assert_eq!(
            artifact_dir(&format!("{TREE}-out/x"), Some(ROOT), tree()).unwrap(),
            PathBuf::from(format!("{TREE}-out/x"))
        );
    }

    #[test]
    fn artifact_root_refuses_a_relative_root_and_an_absolute_tree_path() {
        assert_eq!(
            artifact_root(Some("rel/out"), tree()).unwrap_err(),
            format!("{ENV} must be an absolute path, got 'rel/out'")
        );
        assert_eq!(
            artifact("/abs", Some(ROOT), tree()).unwrap_err(),
            "a tree path is relative to the checkout, got '/abs'"
        );
        assert!(artifact("target", Some("rel"), tree()).is_err());
    }

    #[test]
    fn artifact_root_writes_paths_as_pathlib_does() {
        assert_eq!(pure_path(""), ".");
        assert_eq!(pure_path("a//b/./c/"), "a/b/c");
        assert_eq!(pure_path("///a"), "/a");
        assert_eq!(pure_path("//a"), "//a");
        assert_eq!(pure_path("a/../b"), "a/../b");
        assert_eq!(pure_join("/a/b/", "c/./d"), "/a/b/c/d");
        assert_eq!(pure_join("/a", "/c"), "/c");
        assert_eq!(pure_join("/", "c"), "/c");
        assert_eq!(pure_join("/a", "."), "/a");
    }
}

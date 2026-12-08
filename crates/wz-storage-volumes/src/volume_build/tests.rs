// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

use super::*;

// `.err()` rather than `unwrap_err()` throughout: the Ok side is a `Box<dyn Volume>`, which is
// not `Debug` and cannot be, the trait being object-safe because it carries no such bound.

/// Turned red by a backend name resolved to something this build does not carry, or a
/// parameter a backend does not read that is ignored rather than refused.
#[test]
fn build_volume_resolves_mem_and_names_what_it_cannot_build() {
    assert!(
        build_volume("mem", &[]).is_ok(),
        "the in-memory backend is unconditional"
    );
    assert!(
        build_volume("memory", &[]).is_ok(),
        "upstream's name for the same backend"
    );
    assert_eq!(
        build_volume("no-such-backend", &[]).err(),
        Some(VolumeBuildError::UnknownBackend(String::from(
            "no-such-backend"
        ))),
        "an unknown backend is refused BY NAME, never substituted"
    );
    assert_eq!(
        build_volume("mem", &[(String::from("root"), String::from("/srv"))]).err(),
        Some(VolumeBuildError::UnknownParameters {
            backend: String::from("mem"),
            keys: vec![String::from("root")],
        }),
    );
}

/// A build without the filesystem backend names `fs` as a backend it does not carry. Turned
/// red by an `fs` arm compiled without the feature.
#[cfg(not(feature = "storage-backend-filesystem"))]
#[test]
fn fs_is_unknown_to_a_build_without_the_filesystem_backend() {
    assert_eq!(
        build_volume("fs", &[(String::from("root"), String::from("/srv/wz"))]).err(),
        Some(VolumeBuildError::UnknownBackend(String::from("fs")))
    );
}

/// The filesystem backend's parameter contract, on the build that carries it. Without a `root`
/// the volume is rooted where upstream's is, which
/// `wz_storage_filesystem::tests::the_root_is_derived_as_upstreams_plugin_derives_it` witnesses
/// without touching this process's environment.
#[cfg(feature = "storage-backend-filesystem")]
#[test]
fn build_volume_fs_takes_an_optional_root_and_reads_nothing_else() {
    assert!(build_volume("fs", &[(String::from("root"), String::from("/srv/wz"))]).is_ok());
    assert_eq!(
        build_volume(
            "fs",
            &[
                (String::from("root"), String::from("/srv/wz")),
                (String::from("rooot"), String::from("/srv/typo")),
            ]
        )
        .err(),
        Some(VolumeBuildError::UnknownParameters {
            backend: String::from("fs"),
            keys: vec![String::from("rooot")],
        }),
        "a typo'd key must not produce a volume rooted somewhere else"
    );
}

#[cfg(feature = "adminspace-config-hotreload")]
mod declared {
    use super::*;

    fn decl(name: &str, paths: Option<&[&str]>, rest: &[(&str, Json5Value)]) -> VolumeDecl {
        let backend = rest.iter().find_map(|(key, value)| match value {
            Json5Value::String(s) if *key == "backend" => Some(s.clone()),
            _ => None,
        });
        VolumeDecl {
            name: String::from(name),
            backend,
            paths: paths.map(|paths| paths.iter().map(|p| String::from(*p)).collect()),
            required: true,
            rest: rest
                .iter()
                .map(|(key, value)| (String::from(*key), value.clone()))
                .collect(),
        }
    }

    /// Turned red by a declaration whose `backend` is handed to the backend as a parameter, or
    /// a value that is not a string that does not reach it as its text.
    #[test]
    fn the_parameters_are_the_rest_but_the_backend_as_text() {
        let volume = decl(
            "v",
            None,
            &[
                ("backend", Json5Value::String(String::from("fs"))),
                ("root", Json5Value::String(String::from("/srv/wz"))),
                ("depth", Json5Value::Number(String::from("0x1f"))),
                ("read_only", Json5Value::Bool(true)),
            ],
        );
        assert_eq!(
            declared_parameters(&volume),
            [
                (String::from("root"), String::from("/srv/wz")),
                (String::from("depth"), String::from("0x1f")),
                (String::from("read_only"), String::from("true")),
            ]
        );
    }

    /// Turned red by a declaration that names no backend resolved to anything but the backend
    /// of its own name, or a refusal of the backend that is not handed back as the backend's.
    #[test]
    fn a_declared_volume_is_built_from_its_backend_or_its_name() {
        assert!(build_declared_volume(&decl("memory", None, &[])).is_ok());
        assert!(build_declared_volume(&decl(
            "v",
            None,
            &[("backend", Json5Value::String(String::from("mem")))]
        ))
        .is_ok());
        assert_eq!(
            build_declared_volume(&decl("v", None, &[])).err(),
            Some(DeclaredVolumeError::Backend(
                VolumeBuildError::UnknownBackend(String::from("v"))
            ))
        );
        assert_eq!(
            build_declared_volume(&decl(
                "v",
                None,
                &[
                    ("backend", Json5Value::String(String::from("mem"))),
                    ("size", Json5Value::Number(String::from("3"))),
                ]
            ))
            .err(),
            Some(DeclaredVolumeError::Backend(
                VolumeBuildError::UnknownParameters {
                    backend: String::from("mem"),
                    keys: vec![String::from("size")],
                }
            ))
        );
    }

    /// Turned red by a build without the loader that builds anything from a library path.
    #[cfg(not(all(unix, feature = "storage-mgr-dynamic-volume-loading")))]
    #[test]
    fn a_build_without_the_loader_refuses_a_library_by_name() {
        let refused = build_declared_volume(&decl("v", Some(&["/no/such/libvolume.so"]), &[]));
        assert!(
            matches!(&refused, Err(DeclaredVolumeError::Library(reason))
                if reason.contains("storage-mgr-dynamic-volume-loading")),
            "{:?}",
            refused.err()
        );
    }

    /// Turned red by a declaration whose libraries all fail that builds a volume, or a refusal
    /// that drops a library's own reason.
    #[cfg(all(unix, feature = "storage-mgr-dynamic-volume-loading"))]
    #[test]
    fn a_library_that_does_not_load_is_named_in_the_refusal() {
        let refused = build_declared_volume(&decl(
            "v",
            Some(&["/no/such/libvolume_a.so", "/no/such/libvolume_b.so"]),
            &[],
        ));
        match refused.err() {
            Some(DeclaredVolumeError::Library(reason)) => {
                assert!(reason.contains("/no/such/libvolume_a.so: "), "{reason}");
                assert!(reason.contains("/no/such/libvolume_b.so: "), "{reason}");
            }
            other => panic!("expected a library refusal, got {other:?}"),
        }
        assert_eq!(
            build_declared_volume(&decl("v", Some(&[]), &[])).err(),
            Some(DeclaredVolumeError::Library(String::from(
                "`__path__` names no library"
            )))
        );
    }
}

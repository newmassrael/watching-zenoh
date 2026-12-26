// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The codecs of a set and the deployment that stores them, by two runs of the pinned generator
//! that state one build.

use std::ffi::{OsStr, OsString};
use std::path::{Path, PathBuf};

use crate::{copy_stripped, Codegen, ScratchDir};

/// What a build says of a codec set beside its documents.
pub struct CodecBuild<'a> {
    /// The codecs the build reads on its hot path; what their bodies read is hot by them.
    pub hot: &'a [&'a str],
    /// The chains read in place by their codec's own reads, each `<codec>.<chain>`: a chain named
    /// here holds the loop of its walk where the codec reads it, and every other calls the one walk
    /// its entry codec's chains share (SCE ADR 0225, D7).
    pub straight_chains: &'a [&'a str],
    /// The deploy input that gives the capacities of the storage profile.
    pub deploy: &'a Path,
    /// The type of that profile, whose file is its name in snake case.
    pub profile: &'a str,
    /// A codec and the feature its module is compiled under, for each that has one.
    pub gates: &'a [(&'a str, &'a str)],
}

impl Codegen {
    /// Codegen the codec documents `stems` of `resource_dir` as one set, with the module of the
    /// bodies they share and the storage profile of `build`, into `out_dir`, the inner attributes
    /// stripped, and answer the names of the files written.
    ///
    /// Both runs write a directory of this call, copied once both have passed, so a set or a
    /// deployment the generator refuses leaves `out_dir` as it was.
    pub fn emit_codecs(
        &self,
        stems: &[&str],
        resource_dir: &Path,
        build: &CodecBuild<'_>,
        out_dir: &Path,
    ) -> Vec<String> {
        let documents: Vec<PathBuf> = stems
            .iter()
            .map(|stem| resource_dir.join(format!("{stem}.scxml")))
            .collect();
        let scratch = ScratchDir::new("wz-codegen-codecs");
        for (what, args) in [
            ("generate", set_args(&documents, build, scratch.path())),
            (
                "deployment",
                deployment_args(&documents, build, scratch.path()),
            ),
        ] {
            if let Err(refusal) = self.codegen.run(args) {
                panic!("sce-codegen {what} for the codec set: {refusal}");
            }
        }
        copy_stripped(scratch.path(), out_dir)
    }
}

/// The run that generates the set.
///
/// The origin-aware projection and the views are properties of the whole set (SCE ADR 0049): a
/// codec's projection or view names those of the codecs it holds, so one run states them for all.
fn set_args(documents: &[PathBuf], build: &CodecBuild<'_>, out: &Path) -> Vec<OsString> {
    let mut args = words(&[
        "generate",
        "--language",
        "rust",
        "--with-imports",
        "--owned-origin",
        "--views",
    ]);
    args.extend(forms(build));
    // The profile is the same whichever chains are read in place, and its run takes no such name.
    if !build.straight_chains.is_empty() {
        args.push("--inline-chain".into());
        args.push(build.straight_chains.join(",").into());
    }
    args.push("--output-dir".into());
    args.push(out.into());
    args.extend(documents.iter().map(OsString::from));
    args
}

/// The run that generates the profile that stores the set.
fn deployment_args(documents: &[PathBuf], build: &CodecBuild<'_>, out: &Path) -> Vec<OsString> {
    let mut args = words(&["deployment", "--name", build.profile, "--deploy"]);
    args.push(build.deploy.into());
    for (codec, feature) in build.gates {
        args.push("--gate".into());
        args.push(format!("{codec}=feature = \"{feature}\"").into());
    }
    args.extend(forms(build));
    args.push("--output-dir".into());
    args.push(out.into());
    args.extend(documents.iter().map(OsString::from));
    args
}

/// Which form each codec of the set takes. A profile states itself to the tables of the codecs the
/// set generated as tables, so both runs are told the same (SCE ADR 0180, D2).
///
/// A body on the hot path is inlined where it is read (ADR 0139 and 0140); every other codec is
/// read once an event and takes the smaller of its two forms by the size model (ADR 0203).
fn forms(build: &CodecBuild<'_>) -> Vec<OsString> {
    let mut args = words(&["--inline-decode-for"]);
    args.push(build.hot.join(",").into());
    args.extend(words(&["--cold-codecs", "smaller"]));
    args
}

fn words(words: &[&str]) -> Vec<OsString> {
    words
        .iter()
        .map(|word| OsStr::new(word).to_owned())
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn build() -> CodecBuild<'static> {
        CodecBuild {
            hot: &["frame", "push"],
            straight_chains: &["undecl_token.extensions", "push.extensions"],
            deploy: Path::new("deploy/node.yaml"),
            profile: "Node",
            gates: &[("push", "codec-push"), ("hello", "codec-hello")],
        }
    }

    fn both() -> [Vec<String>; 2] {
        let documents = [PathBuf::from("src/push.scxml"), "src/hello.scxml".into()];
        let said = |args: Vec<OsString>| -> Vec<String> {
            args.into_iter()
                .map(|arg| arg.into_string().expect("text"))
                .collect()
        };
        [
            said(set_args(&documents, &build(), Path::new("out"))),
            said(deployment_args(&documents, &build(), Path::new("out"))),
        ]
    }

    /// The values `args` gives `flag`, in order.
    fn given<'a>(args: &'a [String], flag: &str) -> Vec<&'a str> {
        args.windows(2)
            .filter(|pair| pair[0] == flag)
            .map(|pair| pair[1].as_str())
            .collect()
    }

    /// Turned red by a form one run is told and the other is not: the profile would state itself to
    /// tables the set does not hold.
    #[test]
    fn both_runs_state_one_build() {
        for args in both() {
            assert_eq!(given(&args, "--inline-decode-for"), ["frame,push"]);
            assert_eq!(given(&args, "--cold-codecs"), ["smaller"]);
            assert_eq!(given(&args, "--output-dir"), ["out"]);
            assert!(args.ends_with(&["src/push.scxml".to_owned(), "src/hello.scxml".to_owned()]));
        }
    }

    /// Turned red by a chain named to neither run, or to the profile's, which refuses the flag.
    #[test]
    fn a_chain_read_in_place_is_named_to_the_set_alone() {
        let [set, deployment] = both();
        assert_eq!(
            given(&set, "--inline-chain"),
            ["undecl_token.extensions,push.extensions"]
        );
        assert!(!deployment.contains(&"--inline-chain".to_owned()));
    }

    /// Turned red by the flag given with no name, which the generator reads as a chain of no name.
    #[test]
    fn a_build_that_names_no_chain_gives_no_flag() {
        let none = CodecBuild {
            straight_chains: &[],
            ..build()
        };
        let args = set_args(&[PathBuf::from("src/push.scxml")], &none, Path::new("out"));
        assert!(!args.contains(&OsString::from("--inline-chain")));
    }

    /// Turned red by a module gated by another predicate than the crate that declares it writes.
    #[test]
    fn a_gate_is_the_cfg_predicate_of_its_feature() {
        let [set, deployment] = both();
        assert!(given(&set, "--gate").is_empty());
        assert_eq!(
            given(&deployment, "--gate"),
            [
                "push=feature = \"codec-push\"",
                "hello=feature = \"codec-hello\""
            ]
        );
        assert_eq!(given(&deployment, "--name"), ["Node"]);
        assert_eq!(given(&deployment, "--deploy"), ["deploy/node.yaml"]);
    }
}

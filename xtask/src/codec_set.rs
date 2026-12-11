// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! What one generation of the codecs reads and writes: the lists of `main.rs`, handed to
//! `forge` in this process, or to `codec-gen` on its command line
//! ([`CodecSet::to_args`], read back by [`CodecSet::from_args`]).

use std::ffi::OsString;
use std::path::PathBuf;

/// The codec set of one generation.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct CodecSet {
    /// The tree the set is generated for; `deploy` is relative to it.
    pub root: PathBuf,
    /// The directory of the codec documents, `<stem>.scxml`.
    pub sources: PathBuf,
    /// The directory the generated files are written to.
    pub out: PathBuf,
    /// The deploy input of the `Node` profile, relative to `root`, as the generated file names it.
    pub deploy: String,
    /// The stems, leaves first.
    pub codecs: Vec<String>,
    /// The roots the receive path reads through.
    pub hot: Vec<String>,
    /// A codec and the feature of `wz-codecs` its module is compiled under.
    pub gates: Vec<(String, String)>,
}

impl CodecSet {
    /// The `codec-gen` command line that names this set.
    pub fn to_args(&self) -> Vec<OsString> {
        let mut args: Vec<OsString> = Vec::new();
        let mut flag = |name: &str, value: OsString| {
            args.push(name.into());
            args.push(value);
        };
        flag("--root", self.root.clone().into_os_string());
        flag("--sources", self.sources.clone().into_os_string());
        flag("--out", self.out.clone().into_os_string());
        flag("--deploy", self.deploy.clone().into());
        for codec in &self.codecs {
            flag("--codec", codec.into());
        }
        for hot in &self.hot {
            flag("--hot", hot.into());
        }
        for (codec, feature) in &self.gates {
            flag("--gate", format!("{codec}={feature}").into());
        }
        args
    }

    /// The set a `codec-gen` command line names, or why it names none.
    pub fn from_args(args: impl IntoIterator<Item = OsString>) -> Result<Self, String> {
        let mut set = Self::default();
        let mut args = args.into_iter();
        while let Some(flag) = args.next() {
            let flag = text("a flag", flag)?;
            let value = args.next().ok_or_else(|| format!("{flag} takes a value"))?;
            match flag.as_str() {
                "--root" => set.root = value.into(),
                "--sources" => set.sources = value.into(),
                "--out" => set.out = value.into(),
                "--deploy" => set.deploy = text(&flag, value)?,
                "--codec" => set.codecs.push(text(&flag, value)?),
                "--hot" => set.hot.push(text(&flag, value)?),
                "--gate" => {
                    let gate = text(&flag, value)?;
                    let (codec, feature) = gate
                        .split_once('=')
                        .filter(|(codec, feature)| !codec.is_empty() && !feature.is_empty())
                        .ok_or_else(|| format!("--gate {gate} is not <codec>=<feature>"))?;
                    set.gates.push((codec.to_owned(), feature.to_owned()));
                }
                other => return Err(format!("no flag {other}")),
            }
        }
        if set.root.as_os_str().is_empty()
            || set.sources.as_os_str().is_empty()
            || set.out.as_os_str().is_empty()
            || set.deploy.is_empty()
            || set.codecs.is_empty()
        {
            return Err(
                "--root, --sources, --out, --deploy and at least one --codec are required".into(),
            );
        }
        Ok(set)
    }
}

/// `value` as text, or why it is not: the lists name codecs and features, which are text.
fn text(what: &str, value: OsString) -> Result<String, String> {
    value
        .into_string()
        .map_err(|value| format!("{what} {} is not UTF-8", value.to_string_lossy()))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn set() -> CodecSet {
        CodecSet {
            root: "/tree".into(),
            sources: "/tree/sources/codecs".into(),
            out: "/tree/out/wz-codecs".into(),
            deploy: "deploy/codec_node.yaml".into(),
            codecs: vec!["zint".into(), "hello".into()],
            hot: vec!["hello".into()],
            gates: vec![("hello".into(), "codec-hello".into())],
        }
    }

    fn args(words: &[&str]) -> Vec<OsString> {
        words.iter().map(OsString::from).collect()
    }

    #[test]
    fn codec_set_read_back_from_its_command_line_is_the_same_set() {
        assert_eq!(CodecSet::from_args(set().to_args()), Ok(set()));
    }

    #[test]
    fn codec_set_keeps_the_order_of_its_codecs() {
        let mut swapped = set();
        swapped.codecs.reverse();
        let read = CodecSet::from_args(swapped.to_args()).unwrap();
        assert_eq!(read.codecs, vec!["hello".to_string(), "zint".to_string()]);
    }

    #[test]
    fn codec_set_refuses_a_flag_with_no_value() {
        let mut words = set().to_args();
        words.push("--codec".into());
        assert_eq!(
            CodecSet::from_args(words),
            Err("--codec takes a value".to_string())
        );
    }

    #[test]
    fn codec_set_refuses_a_flag_it_does_not_know() {
        let mut words = set().to_args();
        words.extend(args(&["--codecs", "zint"]));
        assert_eq!(
            CodecSet::from_args(words),
            Err("no flag --codecs".to_string())
        );
    }

    #[test]
    fn codec_set_refuses_a_gate_without_its_feature() {
        for gate in ["hello", "hello=", "=codec-hello"] {
            let mut words = set().to_args();
            words.extend(args(&["--gate", gate]));
            assert_eq!(
                CodecSet::from_args(words),
                Err(format!("--gate {gate} is not <codec>=<feature>"))
            );
        }
    }

    #[test]
    fn codec_set_refuses_a_line_that_names_no_codec() {
        let mut empty = set();
        empty.codecs.clear();
        assert!(CodecSet::from_args(empty.to_args())
            .unwrap_err()
            .contains("at least one --codec"));
    }

    #[test]
    fn codec_set_refuses_a_line_that_names_no_tree() {
        let mut rootless = set();
        rootless.root = PathBuf::new();
        assert!(CodecSet::from_args(rootless.to_args())
            .unwrap_err()
            .starts_with("--root, --sources"));
    }
}

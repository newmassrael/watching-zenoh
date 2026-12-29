// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The conformance digest of the build a build script runs in: a build states what it is, from
//! the configuration it was built with.
//!
//! # What it is
//!
//! `wz_config.py` prints a build's conformance statement: every capability its ABI exports with
//! whether the build has it, every limit and policy with its value, and a digest of those values
//! alone (`statement_digest`). A tester handed the statement must be able to ask the library it
//! talks to whether it is that build. [`emit`] answers the statement's questions for the build it
//! runs in and writes the digest where the library includes it, and the library hands it out
//! through its C ABI.
//!
//! # Where the answers come from
//!
//! From the three sources the code itself is compiled from, so the digest describes what was
//! compiled and not what someone meant to build:
//!
//! - a capability is supported when the package's cargo feature of that id is on
//!   (`CARGO_FEATURE_<ID>`, which cargo sets from the same resolution as `cfg(feature)`);
//! - a limit is the decimal `WZ_LIMIT_<NAME>` the build's environment states, else its default,
//!   read by the rule `wz-session-core`'s `limit` reads it with: zenoh's own value of a limit a
//!   zenoh preset takes it of, where the session core states it was built for one
//!   (`items::ZENOH_LIMITS_STATED_BY`), zenoh-pico's own bound of a limit it bounds itself, where
//!   the core serves the pico ABI alone (`items::PICO_LIMITS_STATED_BY`), a limit's own default
//!   on a target of 32-bit addresses (`items::TARGET_WIDTH_STATED_BY`), and the declared
//!   default otherwise, a derived limit's raised to the floor of what it is derived from;
//! - a policy is the `WZ_POLICY_<NAME>` value the environment states, else upstream's, read by
//!   the rule of `policy_choice` and `policy_bool`.
//!
//! A value the code would refuse to compile with is refused here too, in the same words, so a
//! digest never describes a build that cannot exist. The questions, their order and their
//! defaults are the declaration's, generated into `items_generated.rs` by
//! `wz_config.py --emit rust-conformance-items` and held to it by `--check`.
//!
//! # The digest
//!
//! SHA-256 over the canonical JSON `wz_config.py` hashes: the object with the keys `abi`, `arm`
//! (`[switch, on]` pairs: the layout switches that are not capabilities, which select the arm
//! of the C types a program allocates), `capabilities` (`[id, supported]` pairs),
//! `catalog_version`, `engine` (`tokio` or `coop`), `format`, `format_version`,
//! `limits` (`[id, value]`), `platform` (`host` or a platform's word) and `policies`
//! (`[id, value]`), keys sorted, no whitespace. The engine is the build's
//! (`wz_config.statement_engine`): the pico ABI's cooperative one, the zenoh-c ABI's cooperative
//! one where the build names its feature and its tokio one otherwise. The platform is read from
//! the pico crate's features by the rule `statement_platform` applies, over the feature list
//! generated into `items_generated.rs`. Every word
//! in it is a declaration word (`wz_config.rust_word`), so no escaping arises; one that would
//! need it is refused rather than escaped differently from the other side. The fixture test below
//! and the selftest arm of `wz_config.py` assert the same digest of the same fixture, so the two
//! writers of this form cannot drift apart unseen.
//!
//! The fixture holds the form; the statement vectors hold the reading. They list builds over the
//! declaration's whole domain: each capability and layout switch alone, each limit off its
//! default, each policy value, and seeded random mixes. Each comes with the digest `wz_config.py`
//! states for it. The test runs `wz_config.py --emit statement-vectors` on the tree it tests, so
//! the vectors are never a copy that could lag the declaration, and reproduces each through
//! [`of_build`], from the same features and environment a build script would see.

#[cfg(test)]
use wz_test_panics as _;

use std::env;
use std::fmt::Write as _;
use std::fs;
use std::path::PathBuf;

use sha2::{Digest, Sha256};

#[path = "items_generated.rs"]
mod items;

/// What a statement states of one build: the words and numbers its digest is taken over.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Statement<'a> {
    /// The statement's `format`.
    pub format: &'a str,
    /// The statement's `format_version`.
    pub format_version: u32,
    /// The declaration's `catalog_version`.
    pub catalog_version: u32,
    /// The ABI the build is of: `core`, `pico` or `c`.
    pub abi: &'a str,
    /// The engine the build runs its sessions on: `tokio` or `coop`.
    pub engine: &'a str,
    /// The platform the build is a library for: `host`, or the word of a platform feature.
    pub platform: &'a str,
    /// Every layout switch of the ABI that is not a capability, in declared order, on or off.
    pub arm: Vec<(&'a str, bool)>,
    /// Every capability the ABI exports, in declared order, with whether the build has it.
    pub capabilities: Vec<(&'a str, bool)>,
    /// Every limit, in declared order, with its value.
    pub limits: Vec<(&'a str, u64)>,
    /// Every policy, in declared order, with its value.
    pub policies: Vec<(&'a str, String)>,
}

impl Statement<'_> {
    /// The canonical JSON the digest is taken over.
    pub fn canonical_json(&self) -> String {
        let mut out = String::new();
        out.push_str("{\"abi\":");
        push_word(&mut out, self.abi);
        out.push_str(",\"arm\":");
        push_flags(&mut out, &self.arm);
        out.push_str(",\"capabilities\":");
        push_flags(&mut out, &self.capabilities);
        let _ = write!(out, ",\"catalog_version\":{}", self.catalog_version);
        out.push_str(",\"engine\":");
        push_word(&mut out, self.engine);
        out.push_str(",\"format\":");
        push_word(&mut out, self.format);
        let _ = write!(out, ",\"format_version\":{}", self.format_version);
        out.push_str(",\"limits\":[");
        for (i, (id, value)) in self.limits.iter().enumerate() {
            if i > 0 {
                out.push(',');
            }
            out.push('[');
            push_word(&mut out, id);
            let _ = write!(out, ",{value}]");
        }
        out.push_str("],\"platform\":");
        push_word(&mut out, self.platform);
        out.push_str(",\"policies\":[");
        for (i, (id, value)) in self.policies.iter().enumerate() {
            if i > 0 {
                out.push(',');
            }
            out.push('[');
            push_word(&mut out, id);
            out.push(',');
            push_word(&mut out, value);
            out.push(']');
        }
        out.push_str("]}");
        out
    }

    /// `sha256:` and the lowercase hex SHA-256 of [`Statement::canonical_json`].
    pub fn digest(&self) -> String {
        let hash = Sha256::digest(self.canonical_json().as_bytes());
        let mut out = String::from("sha256:");
        for byte in hash {
            let _ = write!(out, "{byte:02x}");
        }
        out
    }
}

/// A JSON array of `[word, bool]` pairs.
fn push_flags(out: &mut String, flags: &[(&str, bool)]) {
    out.push('[');
    for (i, (id, on)) in flags.iter().enumerate() {
        if i > 0 {
            out.push(',');
        }
        out.push('[');
        push_word(out, id);
        out.push_str(if *on { ",true]" } else { ",false]" });
    }
    out.push(']');
}

/// A JSON string of a declaration word. A word outside the declaration's alphabet is refused:
/// the other writer of this form does not escape either.
fn push_word(out: &mut String, word: &str) {
    assert!(
        !word.is_empty()
            && word
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'.' | b':' | b'-')),
        "{word:?} is not a declaration word"
    );
    out.push('"');
    out.push_str(word);
    out.push('"');
}

/// A limit's value as `wz-session-core` reads `WZ_LIMIT_<NAME>`: decimal digits only.
fn limit_value(env_name: &str, stated: Option<&str>, default: u64) -> u64 {
    let Some(text) = stated else {
        return default;
    };
    assert!(!text.is_empty(), "a WZ_LIMIT_* value is empty ({env_name})");
    let mut value = 0u64;
    for digit in text.bytes() {
        assert!(
            digit.is_ascii_digit(),
            "a WZ_LIMIT_* value is not a decimal number ({env_name}={text})"
        );
        value = value
            .checked_mul(10)
            .and_then(|v| v.checked_add(u64::from(digit - b'0')))
            .unwrap_or_else(|| panic!("a WZ_LIMIT_* value is out of range ({env_name}={text})"));
    }
    value
}

/// A policy's value as `wz-session-core` reads `WZ_POLICY_<NAME>`: one of its values, exactly.
fn policy_value(env_name: &str, stated: Option<&str>, values: &[&str], upstream: &str) -> String {
    let Some(text) = stated else {
        return upstream.to_owned();
    };
    assert!(
        values.contains(&text),
        "a WZ_POLICY_* value is not one of its policy's choices ({env_name}={text}; {values:?})"
    );
    text.to_owned()
}

/// The statement of a build of `abi`: `has_feature` says whether the package's cargo feature of
/// a capability id or layout switch is on, and `stated` gives the build environment's value of a
/// name, if any.
///
/// # Panics
///
/// On an ABI the declaration does not name, on a limit or policy value the code would refuse
/// to compile with (a policy's value other than upstream's where the build lacks the capability
/// whose code it turns on among them).
pub fn of_build(
    abi: &'static str,
    has_feature: impl Fn(&str) -> bool,
    stated: impl Fn(&str) -> Option<String>,
) -> Statement<'static> {
    assert!(
        items::CAPABILITIES
            .iter()
            .any(|(_, abis)| abis.contains(&abi)),
        "{abi:?} is not an ABI of the declaration"
    );
    // Each C ABI has one engine, the cooperative one, whatever its build names; the core runs on
    // the tokio engine.
    let engine = if abi == "pico" || abi == "c" {
        "coop"
    } else {
        "tokio"
    };
    let platform = if abi == "pico" {
        items::PLATFORM_FEATURES
            .iter()
            .find(|&&(feature, _)| has_feature(feature))
            .map_or("host", |&(_, platform)| platform)
    } else {
        "host"
    };
    let zenoh = core_word(items::ZENOH_LIMITS_STATED_BY, &stated).unwrap_or(false);
    let pico = core_word(items::PICO_LIMITS_STATED_BY, &stated).unwrap_or(abi == "pico");
    let narrow = stated(items::TARGET_WIDTH_STATED_BY).is_some_and(|width| width != "64");
    let unstated = |env_name: &str, default: u64| {
        own_default(items::ZENOH_LIMITS, env_name, zenoh)
            .or_else(|| own_default(items::PICO_LIMITS, env_name, pico))
            // A platform other than the host is a target with no operating system, as for a
            // policy's domain.
            .or_else(|| own_default(items::NO_OS_LIMITS, env_name, platform != "host"))
            .or_else(|| own_default(items::NARROW_LIMITS, env_name, narrow))
            .unwrap_or(default)
    };
    policy_domains(stated(items::POLICY_DOMAINS_ENV).as_deref());
    // A capability another ABI exports is no feature of this one's crate, so it carries no policy
    // here.
    let carries = |id: &str| {
        has_feature(id)
            && items::CAPABILITIES
                .iter()
                .any(|(name, abis)| *name == id && abis.contains(&abi))
    };
    Statement {
        format: items::FORMAT,
        format_version: items::FORMAT_VERSION,
        catalog_version: items::CATALOG_VERSION,
        abi,
        engine,
        platform,
        arm: items::ARM
            .iter()
            .filter(|(_, abis)| abis.contains(&abi))
            .map(|(id, _)| (*id, has_feature(id)))
            .collect(),
        capabilities: items::CAPABILITIES
            .iter()
            .filter(|(_, abis)| abis.contains(&abi))
            .map(|(id, _)| (*id, has_feature(id)))
            .collect(),
        limits: items::LIMITS
            .iter()
            .map(|(id, env_name, _)| (*id, built_limit(env_name, &unstated, &stated)))
            .collect(),
        policies: items::POLICIES
            .iter()
            .map(|(id, env_name, values, default)| {
                let unstated = original_value(abi, env_name, &carries, &stated)
                    .unwrap_or_else(|| built_default(env_name, values, default, &carries));
                let value = policy_value(env_name, stated(env_name).as_deref(), values, unstated);
                refuse_uncarried(env_name, &value, values, &carries);
                (*id, value)
            })
            .collect(),
    }
}

/// What the session core states under `name` (`items::ZENOH_LIMITS_STATED_BY`,
/// `items::PICO_LIMITS_STATED_BY`): `1` it is so, `0` it is not, nothing where it states none. Any
/// other word is refused, as a statement the core never makes would describe a build that
/// cannot exist.
fn core_word(name: &str, stated: &impl Fn(&str) -> Option<String>) -> Option<bool> {
    match stated(name).as_deref() {
        None => None,
        Some("0") => Some(false),
        Some("1") => Some(true),
        Some(other) => panic!("{name} is neither `0` nor `1` ({other})"),
    }
}

/// The value of the limit stated by `env_name` in the build: what the environment states, else
/// `unstated` of its declared default, raised to the floor the build's values of its sources make
/// where it is derived from others (`items::LIMIT_FLOORS`).
fn built_limit(
    env_name: &str,
    unstated: &impl Fn(&str, u64) -> u64,
    stated: &impl Fn(&str) -> Option<String>,
) -> u64 {
    let &(_, _, default) = items::LIMITS
        .iter()
        .find(|&&(_, name, _)| name == env_name)
        .expect("a limit of the declaration");
    let text = stated(env_name);
    let value = limit_value(env_name, text.as_deref(), unstated(env_name, default));
    let floor = items::LIMIT_FLOORS
        .iter()
        .find(|&&(name, ..)| text.is_none() && name == env_name);
    let Some(&(_, sources, each, plus)) = floor else {
        return value;
    };
    sources.iter().fold(value, |value, source| {
        let of = built_limit(source, unstated, stated);
        value.max(of.saturating_mul(each).saturating_add(plus))
    })
}

/// The rule the session core reads for the allowances a build does not state
/// (`WZ_POLICY_DOMAINS`), `full` or `defaults`: refused in any other word, as the build refuses
/// it. It decides no value a statement holds, since the own value of the ABI's original is kept
/// under either rule.
fn policy_domains(stated: Option<&str>) {
    match stated {
        None | Some("full" | "defaults") => {}
        Some(other) => panic!(
            "{} is neither `full` nor `defaults` ({other})",
            items::POLICY_DOMAINS_ENV
        ),
    }
}

/// The default `rows` (`items::ZENOH_LIMITS` and its two siblings) give the limit stated by
/// `env_name`, in the builds they are the defaults of (`reached`); `None` elsewhere, or where they
/// hold none of it.
fn own_default(rows: &[(&str, u64)], env_name: &str, reached: bool) -> Option<u64> {
    rows.iter()
        .find(|&&(name, _)| reached && name == env_name)
        .map(|&(_, value)| value)
}

/// The own value of the policy stated by `env_name` in the original `abi` stands in for
/// (`items::ORIGINAL_DEFAULTS`), which a build that states none runs where its domain holds it, as
/// the ABI's sessions open at it; `None` where the original has no value of its own or the
/// domain leaves it out. The domain holds it as the session core's build decides: the build carries
/// the capability whose code the policy turns on (`items::CARRIED`), and its allowance
/// (`<env_name>_ALLOWS_<VALUE>`) is `on` or unstated: the ABI's crate builds the session core for
/// its original (`original-<original>`), which keeps that value beside the build's defaults
/// whatever rule its other allowances follow (`Domain::keeping`).
fn original_value(
    abi: &str,
    env_name: &str,
    has_feature: &impl Fn(&str) -> bool,
    stated: &impl Fn(&str) -> Option<String>,
) -> Option<&'static str> {
    let original = items::ORIGINALS
        .iter()
        .find(|&&(of, _)| of == abi)
        .map(|&(_, original)| original)?;
    let own = items::ORIGINAL_DEFAULTS
        .iter()
        .find(|&&(name, of, _)| name == env_name && of == original)
        .map(|&(_, _, own)| own)?;
    let uncarried = items::CARRIED
        .iter()
        .any(|&(name, capability)| name == env_name && !has_feature(capability));
    if uncarried {
        return None;
    }
    let allows = allows_name(env_name, own);
    let allowed = match stated(&allows).as_deref() {
        None | Some("on") => true,
        Some("off") => false,
        Some(other) => {
            panic!("a WZ_POLICY_*_ALLOWS_* value is neither `on` nor `off` ({allows}={other})")
        }
    };
    allowed.then_some(own)
}

/// The name that says whether a build allows `value` of the policy stated by `env_name`:
/// `<env_name>_ALLOWS_<VALUE>`, the value's words in capitals joined by `_`.
fn allows_name(env_name: &str, value: &str) -> String {
    format!(
        "{env_name}_ALLOWS_{}",
        value.to_ascii_uppercase().replace('-', "_")
    )
}

/// The value a build runs the policy stated by `env_name` at where nothing states one and its
/// original has no value of its own there: its declared `default`, except a policy that turns on
/// what a capability's code carries (`items::CARRIED`) in a build without that capability, which
/// folds to its first value, the one that runs none of that code, as the session core's build
/// folds it whatever the default.
fn built_default(
    env_name: &str,
    values: &[&'static str],
    default: &'static str,
    has_feature: &impl Fn(&str) -> bool,
) -> &'static str {
    let uncarried = items::CARRIED
        .iter()
        .any(|&(name, capability)| name == env_name && !has_feature(capability));
    match values.first() {
        Some(&first) if uncarried => first,
        _ => default,
    }
}

/// A value other than the first of a policy that turns on what a capability's code carries
/// (`items::CARRIED`), in a build without that capability, is refused as the session core's build
/// refuses it: there the policy's domain is its first value alone.
fn refuse_uncarried(
    env_name: &str,
    value: &str,
    values: &[&str],
    has_feature: impl Fn(&str) -> bool,
) {
    let Some(&(_, capability)) = items::CARRIED.iter().find(|(name, _)| *name == env_name) else {
        return;
    };
    assert!(
        has_feature(capability) || values.first() == Some(&value),
        "{env_name}={value} turns on what capability {capability} carries, which the build does \
         not have"
    );
}

/// The environment name cargo gives a build script for a feature of its package.
fn feature_env(id: &str) -> String {
    format!(
        "CARGO_FEATURE_{}",
        id.to_ascii_uppercase().replace('-', "_")
    )
}

/// For a build script of a C ABI crate of `abi`: write `conformance_digest.rs` into `OUT_DIR`,
/// for the crate to `include!`, and tell cargo to run again when a limit or policy changes.
///
/// The file holds `CONFORMANCE_DIGEST`, the digest as a C string, and two lists for the crate's
/// own tests: the features this script read as on, capabilities and layout switches
/// (`STATED_FEATURES`), and the same names with `cfg!(feature = ...)` as the crate was compiled
/// (`COMPILED_FEATURES`). A test that compares them shows the script read the build the crate is.
///
/// # Panics
///
/// As [`of_build`]; and when `OUT_DIR` is not set or the file cannot be written, which is a
/// build script run outside cargo.
pub fn emit(abi: &'static str) {
    for (_, env_name, _) in items::LIMITS {
        println!("cargo:rerun-if-env-changed={env_name}");
    }
    for (_, env_name, _, _) in items::POLICIES {
        println!("cargo:rerun-if-env-changed={env_name}");
    }
    // What decides whether a build's domain holds an original's own value (`original_value`).
    println!("cargo:rerun-if-env-changed={}", items::POLICY_DOMAINS_ENV);
    // What decides which default a zenoh preset's limits were compiled with (`zenoh_default`).
    println!(
        "cargo:rerun-if-env-changed={}",
        items::ZENOH_LIMITS_STATED_BY
    );
    println!(
        "cargo:rerun-if-env-changed={}",
        items::PICO_LIMITS_STATED_BY
    );
    for (env_name, _, own) in items::ORIGINAL_DEFAULTS {
        println!("cargo:rerun-if-env-changed={}", allows_name(env_name, own));
    }
    let statement = of_build(
        abi,
        |id| env::var_os(feature_env(id)).is_some(),
        |name| match env::var(name) {
            Ok(value) => Some(value),
            Err(env::VarError::NotPresent) => None,
            Err(env::VarError::NotUnicode(_)) => panic!("{name} is not UTF-8"),
        },
    );
    let mut text = String::new();
    text.push_str(
        "// Written by wz-conformance-build for this build; see its crate documentation.\n\n",
    );
    text.push_str(
        "/// The conformance digest of this build, from the configuration it was built with.\n",
    );
    let _ = writeln!(
        text,
        "pub const CONFORMANCE_DIGEST: &core::ffi::CStr = c\"{}\";",
        statement.digest()
    );
    let features: Vec<(&str, bool)> = statement
        .arm
        .iter()
        .chain(&statement.capabilities)
        .copied()
        .collect();
    text.push_str("\n#[cfg(test)]\npub(crate) const STATED_FEATURES: &[(&str, bool)] = &[\n");
    for (id, on) in &features {
        let _ = writeln!(text, "    (\"{id}\", {on}),");
    }
    text.push_str("];\n\n#[cfg(test)]\npub(crate) const COMPILED_FEATURES: &[(&str, bool)] = &[\n");
    for (id, _) in &features {
        let _ = writeln!(text, "    (\"{id}\", cfg!(feature = \"{id}\")),");
    }
    text.push_str("];\n");
    let out = PathBuf::from(env::var_os("OUT_DIR").expect("OUT_DIR is set by cargo"))
        .join("conformance_digest.rs");
    fs::write(&out, text).unwrap_or_else(|e| panic!("writing {}: {e}", out.display()));
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The fixture `wz_config.py --selftest` digests too ("the build script's digest form ...").
    /// Both sides assert this one value, so a change to either writer of the canonical form fails
    /// on its own side.
    fn fixture() -> Statement<'static> {
        Statement {
            format: "conformance-statement",
            format_version: 1,
            catalog_version: 7,
            abi: "pico",
            engine: "tokio",
            platform: "host",
            arm: vec![("x-arm", true)],
            capabilities: vec![("a-cap", true), ("b-cap", false)],
            limits: vec![("L_ONE", 256), ("L_TWO", 0)],
            policies: vec![("p-one", "on".into()), ("p-two", "os-default".into())],
        }
    }

    #[test]
    fn the_fixture_has_the_canonical_form_and_digest_wz_config_gives_it() {
        assert_eq!(
            fixture().canonical_json(),
            "{\"abi\":\"pico\",\"arm\":[[\"x-arm\",true]],\
             \"capabilities\":[[\"a-cap\",true],[\"b-cap\",false]],\
             \"catalog_version\":7,\"engine\":\"tokio\",\
             \"format\":\"conformance-statement\",\"format_version\":1,\
             \"limits\":[[\"L_ONE\",256],[\"L_TWO\",0]],\"platform\":\"host\",\
             \"policies\":[[\"p-one\",\"on\"],[\"p-two\",\"os-default\"]]}"
        );
        assert_eq!(
            fixture().digest(),
            "sha256:dfa69c02112cb5a58e9a3218eda38afcf07323ca53c4941b3d2c338fefe5e740"
        );
    }

    #[test]
    fn the_engine_is_the_abis_and_the_platform_is_read_from_the_pico_crate_s_features() {
        // The pico ABI has one engine whatever its build names, a name the crate no longer has
        // included; the platform is read from its features.
        for named in [
            "os-host",
            "engine-tokio",
            "engine-coop",
            "os-posix",
            "os-windows",
        ] {
            let host = of_build("pico", |id| id == named, |_| None);
            assert_eq!((host.engine, host.platform), ("coop", "host"), "{named}");
        }
        let coop = of_build("pico", |id| id == "os-host", |_| None);
        let zephyr = of_build("pico", |id| id == "os-zephyr", |_| None);
        assert_eq!((zephyr.engine, zephyr.platform), ("coop", "zephyr"));
        assert_ne!(
            zephyr.digest(),
            coop.digest(),
            "the platform alone moves the digest"
        );
        let c = of_build("c", |id| id == "os-zephyr", |_| None);
        assert_eq!((c.engine, c.platform), ("coop", "host"));
    }

    /// A capability the ABI does not export carries no policy in its statement, whatever name a
    /// build turns on. Turned red by reading a policy's carrier as `has_feature` says it in
    /// `of_build`: a policy that defaults to its carried value then moves.
    #[test]
    fn a_capability_of_another_abi_moves_no_policy() {
        for &(id, abis) in items::CAPABILITIES {
            for abi in ["core", "pico", "c"] {
                if !abis.contains(&abi) {
                    assert_eq!(
                        of_build(abi, |name| name == id, |_| None).policies,
                        of_build(abi, |_| false, |_| None).policies,
                        "{id} in {abi}"
                    );
                }
            }
        }
    }

    #[test]
    fn a_zenoh_c_build_states_its_one_engine_whatever_it_names() {
        // The control: a build that names the engine's feature.
        let coop = of_build("c", |id| id == "os-host", |_| None);
        let bare = of_build("c", |_| false, |_| None);
        let router = of_build("c", |id| id == "os-host" || id == "router-node", |_| None);
        assert_eq!(coop.engine, "coop");
        assert_eq!(bare.engine, "coop");
        assert_eq!(router.engine, "coop");
    }

    #[test]
    fn the_zenoh_c_abi_states_its_layout_arm_and_the_pico_abi_has_none() {
        let c = of_build("c", |_| false, |_| None);
        assert!(!c.arm.is_empty());
        assert_eq!(c.arm.len(), items::ARM.len());
        let arm_on = of_build("c", |id| c.arm.iter().any(|(a, _)| *a == id), |_| None);
        assert!(arm_on.arm.iter().all(|(_, on)| *on));
        assert_ne!(arm_on.digest(), c.digest());
        assert!(of_build("pico", |_| true, |_| None).arm.is_empty());
    }

    /// The zenoh-c ABI's build, whose core holds the declared default of every limit; the pico
    /// ABI's holds zenoh-pico's bounds where that has them
    /// (`a_core_that_serves_the_pico_abi_alone_holds_zenoh_picos_own_bounds`). Each policy is at
    /// its original's own value where that has one and the build carries its code, else its
    /// default, and a policy whose capability the build lacks at its first value.
    #[test]
    fn a_build_that_states_nothing_has_every_default_and_its_originals_policies() {
        let s = of_build("c", |_| false, |_| None);
        assert!(s
            .limits
            .iter()
            .zip(items::LIMITS)
            .all(|((_, v), (_, _, d))| v == d));
        assert!(s.policies.iter().zip(items::POLICIES).all(
            |((_, v), (_, env_name, values, default))| {
                let uncarried = items::CARRIED.iter().any(|(name, _)| name == env_name);
                let own = items::ORIGINAL_DEFAULTS
                    .iter()
                    .find(|(name, of, _)| !uncarried && name == env_name && *of == "zenoh-c");
                let unstated = if uncarried { values[0] } else { *default };
                v == own.map_or(unstated, |(_, _, own)| own)
            }
        ));
        assert!(s.capabilities.iter().all(|(_, on)| !on));
        assert!(s.arm.iter().all(|(_, on)| !on));
    }

    /// The value of `id` in a statement.
    fn policy_of<'a>(s: &'a Statement<'_>, id: &str) -> &'a str {
        s.policies
            .iter()
            .find(|(of, _)| *of == id)
            .map(|(_, value)| value.as_str())
            .expect("a policy of the declaration")
    }

    /// A build that states nothing runs a policy at the own value of the original its ABI stands
    /// in for where its domain holds it, as its sessions open at it: zenoh-c's
    /// `handshake-cookie` in every zenoh-c build, one that keeps only its defaults among them
    /// (`WZ_POLICY_DOMAINS=defaults`) too, since the ABI's build keeps its original's value beside
    /// the defaults; and the declared default in every pico build and in a zenoh-c
    /// build whose allowance leaves the value out. A statement of either value is read as stated.
    /// Turned red by a statement that ignores the original, drops its value from a build that
    /// keeps only its defaults, or states it outside the build's domain.
    #[test]
    fn a_build_that_states_nothing_runs_its_originals_own_value_where_its_domain_holds_it() {
        let (env_name, original, own) = items::ORIGINAL_DEFAULTS
            .iter()
            .copied()
            .find(|&(name, of, _)| name == "WZ_POLICY_HANDSHAKE_COOKIE" && of == "zenoh-c")
            .expect("zenoh-c's own handshake-cookie");
        assert_eq!((original, own), ("zenoh-c", "stateless"));
        let id = "handshake-cookie";
        let declared = items::POLICIES
            .iter()
            .find(|(of, _, _, _)| *of == id)
            .map(|(_, _, _, default)| *default)
            .expect("declared");
        assert_eq!(declared, "drawn");
        let selecting = |name: &str| name == "os-host" || name == "config-policy";
        assert_eq!(policy_of(&of_build("c", |_| false, |_| None), id), own);
        assert_eq!(
            policy_of(&of_build("pico", selecting, |_| None), id),
            declared
        );
        let host = |name: &str| name == "os-host";
        assert_eq!(policy_of(&of_build("pico", host, |_| None), id), declared);
        let defaults =
            |name: &str| (name == items::POLICY_DOMAINS_ENV).then(|| String::from("defaults"));
        assert_eq!(policy_of(&of_build("c", |_| false, defaults), id), own);
        let full = |name: &str| (name == items::POLICY_DOMAINS_ENV).then(|| String::from("full"));
        assert_eq!(policy_of(&of_build("c", |_| false, full), id), own);
        let allows = allows_name(env_name, own);
        let left_out = |name: &str| (name == allows).then(|| String::from("off"));
        assert_eq!(policy_of(&of_build("c", |_| false, left_out), id), declared);
        let stated = |name: &str| (name == env_name).then(|| declared.to_owned());
        assert_eq!(policy_of(&of_build("c", |_| false, stated), id), declared);
    }

    /// A policy that turns on what a capability carries and defaults to its value that runs the
    /// code (`tls-empty-roots-refused`, on as zenoh-pico) is that value in a build with the
    /// capability, and folds to its first value, `off`, in one without it, where the policy has
    /// no behaviour: such a build is stated, not refused. Turned red by a statement that reads
    /// the declared default where the build lacks the capability (`built_default`).
    #[test]
    fn a_carried_policy_folds_to_its_first_value_in_a_build_without_its_capability() {
        let id = "tls-empty-roots-refused";
        let &(env_name, capability) = items::CARRIED
            .iter()
            .find(|(name, _)| *name == "WZ_POLICY_TLS_EMPTY_ROOTS_REFUSED")
            .expect("a carried policy");
        let declared = items::POLICIES
            .iter()
            .find(|(_, name, _, _)| *name == env_name)
            .map(|(_, _, _, default)| *default)
            .expect("declared");
        assert_eq!(declared, "on");
        let with = |name: &str| name == capability;
        assert_eq!(policy_of(&of_build("pico", with, |_| None), id), "on");
        assert_eq!(policy_of(&of_build("pico", |_| false, |_| None), id), "off");
        assert_eq!(policy_of(&of_build("core", |_| false, |_| None), id), "off");
        let off = |name: &str| (name == env_name).then(|| "off".to_owned());
        assert_eq!(policy_of(&of_build("pico", with, off), id), "off");
    }

    #[test]
    fn a_statement_lists_the_capabilities_of_its_abi_only() {
        for abi in ["core", "pico", "c"] {
            let s = of_build(abi, |_| true, |_| None);
            let want: Vec<&str> = items::CAPABILITIES
                .iter()
                .filter(|(_, abis)| abis.contains(&abi))
                .map(|(id, _)| *id)
                .collect();
            assert_eq!(
                s.capabilities.iter().map(|(id, _)| *id).collect::<Vec<_>>(),
                want
            );
        }
    }

    #[test]
    fn a_stated_limit_and_policy_are_read_and_change_the_digest() {
        let (limit_id, limit_env, default) = items::LIMITS[0];
        // One no capability carries: the build stated here has none, and is refused another value of
        // a policy that turns one on
        // (`a_carried_policy_turned_on_without_its_capability_is_refused`).
        let &(policy_id, policy_env, values, upstream) = items::POLICIES
            .iter()
            .find(|(_, env, _, _)| items::CARRIED.iter().all(|(carried, _)| carried != env))
            .expect("a policy no capability carries");
        let other = *values
            .iter()
            .find(|v| **v != upstream)
            .expect("a policy has two values");
        let base = of_build("c", |_| false, |_| None);
        let moved = of_build(
            "c",
            |_| false,
            |name| {
                if name == limit_env {
                    Some((default + 1).to_string())
                } else if name == policy_env {
                    Some(other.to_owned())
                } else {
                    None
                }
            },
        );
        assert!(moved.limits.contains(&(limit_id, default + 1)));
        assert!(moved.policies.contains(&(policy_id, other.to_owned())));
        assert_ne!(base.digest(), moved.digest());
    }

    /// A build for a platform other than the host takes each limit's default for a target with no
    /// operating system, as the session core compiles it there, a host build the declared one, and
    /// a value the environment states is read as stated on either. Red on a statement that reads
    /// the declared default on the platform, or lets the platform's outrank what is stated.
    #[test]
    fn a_platforms_build_states_each_limits_default_for_no_operating_system() {
        let &(env_name, bare) = items::NO_OS_LIMITS
            .iter()
            .find(|&&(name, _)| name == "WZ_LIMIT_MAX_LOCATOR_LEN")
            .expect("the locator's length has a default for no operating system");
        let &(id, _, default) = items::LIMITS
            .iter()
            .find(|&&(_, name, _)| name == env_name)
            .expect("a limit of the declaration");
        assert!(bare < default);
        let value = |s: &Statement<'_>| {
            s.limits
                .iter()
                .find(|(of, _)| *of == id)
                .map(|&(_, value)| value)
        };
        let zephyr = of_build("pico", |id| id == "os-zephyr", |_| None);
        assert_eq!(zephyr.platform, "zephyr");
        assert_eq!(value(&zephyr), Some(bare));
        assert_eq!(
            value(&of_build("pico", |id| id == "os-host", |_| None)),
            Some(default)
        );
        assert_eq!(value(&of_build("c", |_| false, |_| None)), Some(default));
        let stated = of_build(
            "pico",
            |id| id == "os-zephyr",
            |name| (name == env_name).then(|| (bare + 1).to_string()),
        );
        assert_eq!(value(&stated), Some(bare + 1));
    }

    /// A build for a target of 32-bit addresses takes each limit's default for one, a build for a
    /// 64-bit target and one told no width the declared default; what the environment states is
    /// kept on it, and an image with no operating system takes its own default whatever its width.
    /// Red on a statement that reads no width, or that lets the width's default outrank either.
    #[test]
    fn a_32_bit_targets_build_states_each_limits_default_for_its_addresses() {
        let &(env_name, narrow) = items::NARROW_LIMITS
            .iter()
            .find(|&&(name, _)| name == "WZ_LIMIT_MAX_ADVANCED_SUBSCRIBERS")
            .expect("the advanced subscribers have a default for 32-bit addresses");
        let &(id, _, default) = items::LIMITS
            .iter()
            .find(|&&(_, name, _)| name == env_name)
            .expect("a limit of the declaration");
        let &(_, bare) = items::NO_OS_LIMITS
            .iter()
            .find(|&&(name, _)| name == env_name)
            .expect("they have a default for no operating system too");
        assert!(bare < narrow && narrow < default);
        let value = |platform: &str, width: Option<&str>, says: Option<u64>| {
            of_build(
                "pico",
                |id| id == platform,
                |name| {
                    if name == items::TARGET_WIDTH_STATED_BY {
                        width.map(str::to_owned)
                    } else if name == env_name {
                        says.map(|value| value.to_string())
                    } else {
                        None
                    }
                },
            )
            .limits
            .iter()
            .find(|(of, _)| *of == id)
            .map(|&(_, value)| value)
        };
        assert_eq!(value("os-host", Some("32"), None), Some(narrow));
        assert_eq!(value("os-host", Some("64"), None), Some(default));
        assert_eq!(value("os-host", None, None), Some(default));
        assert_eq!(value("os-host", Some("32"), Some(default)), Some(default));
        assert_eq!(value("os-zephyr", Some("32"), None), Some(bare));
    }

    /// A core that states it was built for a zenoh preset takes zenoh's own value of each limit
    /// the preset takes it of, a statement of the limit over it is read as stated, and a core
    /// that states nothing or `0` keeps every default. Red on a reading that ignores the core's
    /// statement, or lets it outrank what the environment states.
    #[test]
    fn a_core_built_for_a_zenoh_preset_states_zenohs_own_limits() {
        let &(env_name, zenoh) = items::ZENOH_LIMITS
            .first()
            .expect("the declaration has a limit a zenoh preset takes zenoh's value of");
        let &(id, _, default) = items::LIMITS
            .iter()
            .find(|&&(_, name, _)| name == env_name)
            .expect("a limit of the declaration");
        assert_ne!(zenoh, default);
        let value = |s: &Statement<'_>| {
            s.limits
                .iter()
                .find(|(of, _)| *of == id)
                .map(|&(_, value)| value)
        };
        let core = |word: &'static str| {
            move |name: &str| (name == items::ZENOH_LIMITS_STATED_BY).then(|| word.to_owned())
        };
        let built = of_build("c", |_| false, core("1"));
        assert_eq!(value(&built), Some(zenoh));
        assert_eq!(value(&of_build("c", |_| false, core("0"))), Some(default));
        assert_eq!(value(&of_build("c", |_| false, |_| None)), Some(default));
        assert_ne!(built.digest(), of_build("c", |_| false, |_| None).digest());
        let stated = of_build(
            "c",
            |_| false,
            |name| {
                if name == items::ZENOH_LIMITS_STATED_BY {
                    Some("1".to_owned())
                } else {
                    (name == env_name).then(|| default.to_string())
                }
            },
        );
        assert_eq!(value(&stated), Some(default));
    }

    /// The pico ABI's build takes zenoh-pico's own bound of each limit it bounds itself, as the
    /// Kconfig's defaults do, and keeps what it states; one whose core states it serves another
    /// original's ABI too, and the zenoh-c ABI's, hold the declared default. Red on a reading that
    /// leaves the presets to the Kconfig, or that ignores the core's word.
    #[test]
    fn a_core_that_serves_the_pico_abi_alone_holds_zenoh_picos_own_bounds() {
        let value = |s: &Statement<'_>, id: &str| {
            s.limits
                .iter()
                .find(|(of, _)| *of == id)
                .map(|&(_, value)| value)
        };
        let core = |word: &'static str| {
            move |name: &str| (name == items::PICO_LIMITS_STATED_BY).then(|| word.to_owned())
        };
        assert!(!items::PICO_LIMITS.is_empty());
        for &(env_name, pico) in items::PICO_LIMITS {
            let &(id, _, default) = items::LIMITS
                .iter()
                .find(|&&(_, name, _)| name == env_name)
                .expect("a limit of the declaration");
            assert!(pico < default, "{id}");
            let unstated = of_build("pico", |_| false, |_| None);
            assert_eq!(value(&unstated, id), Some(pico));
            let alone = of_build("pico", |_| false, core("1"));
            assert_eq!(value(&alone, id), Some(pico));
            let beside = of_build("pico", |_| false, core("0"));
            assert_eq!(value(&beside, id), Some(default));
            let c = of_build("c", |_| false, |_| None);
            assert_eq!(value(&c, id), Some(default));
            let stated = of_build(
                "pico",
                |_| false,
                |name| (name == env_name).then(|| default.to_string()),
            );
            assert_eq!(value(&stated, id), Some(default));
        }
    }

    /// A derived limit nothing states holds what the build's value of its source makes it hold,
    /// and one that is stated is read as stated. Red on a reading of its default alone.
    #[test]
    fn a_derived_limit_is_raised_to_the_floor_its_sources_make() {
        let &(env_name, sources, each, plus) = items::LIMIT_FLOORS
            .first()
            .expect("the declaration has a derived limit");
        let &(id, ..) = items::LIMITS
            .iter()
            .find(|&&(_, name, _)| name == env_name)
            .expect("a limit of the declaration");
        let wide = 60_000u64;
        let source = sources.first().copied().expect("it has a source");
        let value = |own: Option<u64>| {
            let built = of_build(
                "pico",
                |_| false,
                |name| {
                    let own = own.filter(|_| name == env_name);
                    let wide = (name == source).then_some(wide);
                    own.or(wide).map(|value| value.to_string())
                },
            );
            let (_, value) = *built.limits.iter().find(|(of, _)| *of == id).expect(id);
            value
        };
        assert_eq!(value(None), wide * each + plus);
        assert_eq!(value(Some(1)), 1);
    }

    #[test]
    #[should_panic(expected = "is neither `full` nor `defaults`")]
    fn a_rule_of_the_domains_in_no_word_of_it_is_refused() {
        of_build(
            "pico",
            |_| false,
            |name: &str| (name == items::POLICY_DOMAINS_ENV).then(|| String::from("some")),
        );
    }

    #[test]
    #[should_panic(expected = "is neither `0` nor `1`")]
    fn a_core_statement_in_no_word_of_it_is_refused() {
        core_word(items::ZENOH_LIMITS_STATED_BY, &|_: &str| {
            Some("2".to_owned())
        });
    }

    #[test]
    #[should_panic(expected = "not a decimal number")]
    fn a_limit_that_is_not_decimal_is_refused_as_the_code_refuses_it() {
        limit_value("WZ_LIMIT_X", Some("0x10"), 1);
    }

    #[test]
    #[should_panic(expected = "is empty")]
    fn an_empty_limit_is_refused() {
        limit_value("WZ_LIMIT_X", Some(""), 1);
    }

    #[test]
    #[should_panic(expected = "not one of its policy's choices")]
    fn a_policy_value_outside_its_choices_is_refused() {
        policy_value("WZ_POLICY_X", Some("maybe"), &["off", "on"], "off");
    }

    /// A policy that turns on what a capability carries is read at another value where the build
    /// has the capability, and refused there where it has not.
    #[test]
    fn a_carried_policy_turned_on_without_its_capability_is_refused() {
        let &(env_name, capability) = items::CARRIED
            .first()
            .expect("the declaration has a policy a capability carries");
        let on = |name: &str| (name == env_name).then(|| "on".to_owned());
        let with = of_build("pico", |id| id == capability, on);
        assert!(with.policies.iter().any(|(_, value)| value == "on"));
        let without = std::panic::catch_unwind(|| of_build("pico", |_| false, on));
        assert!(without.is_err());
    }

    #[test]
    #[should_panic(expected = "not an ABI of the declaration")]
    fn an_abi_the_declaration_does_not_name_is_refused() {
        of_build("rust", |_| false, |_| None);
    }

    #[test]
    fn a_feature_is_read_from_cargos_name_for_it() {
        assert_eq!(
            feature_env("multicast-transport"),
            "CARGO_FEATURE_MULTICAST_TRANSPORT"
        );
    }
}

/// The statement vectors against the generator that states them. Its subject is the agreement of
/// the two writers of one digest: `wz_config.py`, run on the tree under test as a process of its
/// own, and [`of_build`]. A copy of the vectors kept in the tree would be a generated file every
/// change of the declaration moves (docs/design/generated-output-at-build.md).
#[cfg(test)]
mod generator_agreement {
    use super::*;

    /// The statement vectors as `wz_config.py --emit statement-vectors` prints them for the
    /// declaration of the tree under test. Python reads the declaration with the ABI crates' roots
    /// (their `rides_on_any` cfgs), zenoh's default configuration and its own memory budget, so
    /// those are this test's reads too. The modules it imports follow from naming the program.
    fn stated_vectors() -> serde_json::Value {
        use wz_codegen_build::data;

        let generator = data("scripts/lib/wz_config.py");
        let _declaration = data("deploy/wz-config.toml");
        let _defaults = data("crates/wz-zenoh/DEFAULT_CONFIG.json5");
        let _budgets = data("scripts/lib/tool_budgets.toml");
        let _abi_roots = [
            data("crates/wz-capi-pico/src/lib.rs"),
            data("crates/wz-capi-c/src/lib.rs"),
        ];
        let printed = std::process::Command::new("python3")
            .arg("-I")
            .arg(&generator)
            .args(["--emit", "statement-vectors"])
            .output()
            .expect("python3 runs");
        assert!(
            printed.status.success(),
            "wz_config.py --emit statement-vectors ended {}: {}",
            printed.status,
            String::from_utf8_lossy(&printed.stderr)
        );
        serde_json::from_slice(&printed.stdout).expect("the printed vectors are JSON")
    }

    /// Every build `wz_config.py --emit statement-vectors` states has, read the way a build script
    /// reads it, the digest the statement gives it. The test also requires that every name a
    /// vector states is one `of_build` asked for. A name nobody reads would let a vector state
    /// nothing and pass.
    #[test]
    fn every_statement_vector_has_the_digest_wz_config_states_for_it() {
        use std::cell::RefCell;

        let doc = stated_vectors();
        let vectors = doc["vectors"].as_array().expect("the output lists vectors");
        assert!(!vectors.is_empty(), "the output lists no vector");
        let mut wrong = Vec::new();
        for v in vectors {
            let case = v["case"].as_str().expect("a vector names its case");
            let abi = ["core", "pico", "c"]
                .into_iter()
                .find(|abi| v["abi"] == *abi)
                .unwrap_or_else(|| panic!("{case}: an ABI the declaration does not name"));
            let features: Vec<&str> = v["features"]
                .as_array()
                .expect("a vector lists its features")
                .iter()
                .map(|f| f.as_str().expect("a feature is a word"))
                .collect();
            let env = v["env"]
                .as_object()
                .expect("a vector states its environment");
            // A build the declaration refuses has no statement: reading it refuses too.
            if v["refused"].as_bool() == Some(true) {
                let read = std::panic::catch_unwind(|| {
                    of_build(
                        abi,
                        |id| features.contains(&id),
                        |name| {
                            env.get(name)
                                .map(|value| value.as_str().expect("a value is text").to_owned())
                        },
                    )
                    .digest()
                });
                if read.is_ok() {
                    wrong.push(format!(
                        "{abi} {case}: stated, where wz_config.py refuses it"
                    ));
                }
                continue;
            }
            let asked = RefCell::new(Vec::new());
            let statement = of_build(
                abi,
                |id| features.contains(&id),
                |name| {
                    asked.borrow_mut().push(name.to_owned());
                    env.get(name)
                        .map(|value| value.as_str().expect("a value is text").to_owned())
                },
            );
            let unread: Vec<&String> = env
                .keys()
                .filter(|name| !asked.borrow().contains(*name))
                .collect();
            assert!(
                unread.is_empty(),
                "{abi} {case}: the build script reads no {unread:?}"
            );
            let want = v["digest"].as_str().expect("a vector has a digest");
            if statement.digest() != want {
                wrong.push(format!(
                    "{abi} {case}: {} where wz_config.py states {want}; read as {}",
                    statement.digest(),
                    statement.canonical_json()
                ));
            }
        }
        assert!(
            wrong.is_empty(),
            "{} of {} vectors differ:\n{}",
            wrong.len(),
            vectors.len(),
            wrong.join("\n")
        );
    }
}

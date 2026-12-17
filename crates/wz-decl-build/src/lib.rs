// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The declaration's Rust outputs, made where they are compiled.
//!
//! A build script calls [`emit_feature_bits`] with the declaration's path and its `OUT_DIR`; the
//! crate includes the file it writes. The declaration is `deploy/wz-config.toml`; a build script
//! names it from its own manifest directory, so the build of every tree reads that tree's.
//!
//! # What is read, and what is refused
//!
//! Only what an output needs, read as strictly as the output's text depends on it: a value that
//! would make no Rust, or two capabilities on one bit, is refused with the capability's id, and the
//! build fails on it. Whether the declaration holds to the rest of its rules is
//! `wz_config.py --check`'s, as it was when the output was committed.
//!
//! # The features word
//!
//! [`Declaration::feature_bits`]: one constant for each capability that declares an
//! `observation_bit`, in bit order (and by id where two would share one, which is refused), the
//! table of them with each id, and `built_feature_bits!`, the word of the instruments the crate
//! that expands it was built with. The names are the id in upper case with `_` for `-`.

use std::fmt;
use std::fs;
use std::path::{Path, PathBuf};

/// The file [`emit_feature_bits`] writes into `OUT_DIR`.
pub const FEATURE_BITS_FILE: &str = "feature_bits_generated.rs";

/// The first lines of the file [`emit_feature_bits`] writes, before [`Declaration::feature_bits`].
pub const FILE_HEADER: &str =
    "// GENERATED from deploy/wz-config.toml by the build script, through wz-decl-build.\n\n";

/// The highest bit of the `features` word, a `u64`.
const LAST_BIT: i64 = 63;

/// Why the declaration makes no output.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Refused {
    /// The file could not be read or written.
    Io {
        /// The path.
        path: PathBuf,
        /// What the system said.
        why: String,
    },
    /// The text is no TOML.
    NotToml(String),
    /// A `[[capability]]` is not what an output can be made of.
    Capability {
        /// Its id, or its place among the capabilities when it has none.
        which: String,
        /// What is wrong with it.
        why: String,
    },
    /// Two capabilities declare one `observation_bit`.
    BitTaken {
        /// The bit.
        bit: u8,
        /// The capability declared first with it.
        first: String,
        /// The one after.
        second: String,
    },
}

impl fmt::Display for Refused {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Refused::Io { path, why } => write!(f, "{}: {why}", path.display()),
            Refused::NotToml(why) => write!(f, "the declaration is no TOML: {why}"),
            Refused::Capability { which, why } => write!(f, "capability {which}: {why}"),
            Refused::BitTaken { bit, first, second } => write!(
                f,
                "capabilities {first} and {second} both declare observation_bit = {bit}"
            ),
        }
    }
}

impl std::error::Error for Refused {}

/// One capability, as much of it as an output reads.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Capability {
    id: String,
    observation_bit: Option<u8>,
}

/// The declaration, read for its outputs.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Declaration {
    capabilities: Vec<Capability>,
}

impl Declaration {
    /// The declaration at `path`.
    pub fn read(path: &Path) -> Result<Self, Refused> {
        let text = fs::read_to_string(path).map_err(|e| Refused::Io {
            path: path.to_path_buf(),
            why: e.to_string(),
        })?;
        Self::parse(&text)
    }

    /// The declaration whose text is `text`.
    pub fn parse(text: &str) -> Result<Self, Refused> {
        let table: toml::Table = text
            .parse()
            .map_err(|e: toml::de::Error| Refused::NotToml(e.to_string()))?;
        let rows = match table.get("capability") {
            None => &[][..],
            Some(toml::Value::Array(rows)) => rows.as_slice(),
            Some(_) => {
                return Err(Refused::NotToml(
                    "`capability` is not an array of tables".to_string(),
                ))
            }
        };
        let capabilities = rows
            .iter()
            .enumerate()
            .map(|(at, row)| capability(at, row))
            .collect::<Result<Vec<_>, _>>()?;
        Ok(Declaration { capabilities })
    }

    /// The text of the features word's file: each capability with an `observation_bit`, as
    /// [the crate](crate) says.
    pub fn feature_bits(&self) -> Result<String, Refused> {
        let mut named: Vec<(u8, &str)> = self
            .capabilities
            .iter()
            .filter_map(|c| c.observation_bit.map(|bit| (bit, c.id.as_str())))
            .collect();
        named.sort_unstable();
        for pair in named.windows(2) {
            if pair[0].0 == pair[1].0 {
                return Err(Refused::BitTaken {
                    bit: pair[0].0,
                    first: pair[0].1.to_string(),
                    second: pair[1].1.to_string(),
                });
            }
        }
        let mut out = String::new();
        for (bit, id) in &named {
            out += &format!("pub(super) const {}: u64 = 1 << {bit};\n", constant(id));
        }
        out += &format!(
            "\npub(super) const NAMES: [(u64, &str); {}] = [\n",
            named.len()
        );
        for (_, id) in &named {
            out += &format!("    ({}, \"{id}\"),\n", constant(id));
        }
        out += "];\n";
        out += concat!(
            "\n",
            "/// The `features` word of the instruments the CALLING crate was built with: the bit of each\n",
            "/// capability whose cargo feature is on in that crate (`cfg!` is read where the macro is\n",
            "/// expanded). The list is the declaration's, so a crate states no list of its own.\n",
            "#[macro_export]\n",
            "macro_rules! built_feature_bits {\n",
            "    () => {{\n",
            "        // A crate that has no such feature reads it as off; the lint that asks for a feature\n",
            "        // to be declared is for a typo, and each name here is the declaration's.\n",
            "        let mut word = 0u64;\n",
        );
        for (_, id) in &named {
            let var = id.replace('-', "_");
            out += "        #[allow(unexpected_cfgs)]\n";
            out += &format!("        let {var} = cfg!(feature = \"{id}\");\n");
            out += &format!("        if {var} {{\n");
            out += &format!(
                "            word |= $crate::resource_snapshot::feature_bits::{};\n",
                constant(id)
            );
            out += "        }\n";
        }
        out += "        word\n    }};\n}\n";
        Ok(out)
    }
}

/// The capability at `at` of the `[[capability]]` array.
fn capability(at: usize, row: &toml::Value) -> Result<Capability, Refused> {
    let place = || format!("#{at}");
    let Some(table) = row.as_table() else {
        return Err(Refused::Capability {
            which: place(),
            why: "is not a table".to_string(),
        });
    };
    let id = match table.get("id") {
        Some(toml::Value::String(id)) => id.clone(),
        _ => {
            return Err(Refused::Capability {
                which: place(),
                why: "has no string `id`".to_string(),
            })
        }
    };
    let observation_bit = match table.get("observation_bit") {
        None => None,
        Some(toml::Value::Integer(bit)) if (0..=LAST_BIT).contains(bit) => u8::try_from(*bit).ok(),
        Some(other) => {
            let shown = match other {
                toml::Value::Integer(n) => n.to_string(),
                v => format!("a {}", v.type_str()),
            };
            return Err(Refused::Capability {
                which: id,
                why: format!(
                    "observation_bit = {shown} is no bit of the 64-bit features word (0 to {LAST_BIT})"
                ),
            });
        }
    };
    // The id names Rust items only where it has a bit: another capability's id is no output's.
    if observation_bit.is_some() && !names_rust_items(&id) {
        return Err(Refused::Capability {
            which: id,
            why: "its id is not lower-case words joined by `-`, so it names no Rust item"
                .to_string(),
        });
    }
    Ok(Capability {
        id,
        observation_bit,
    })
}

/// Whether `id` is lower-case words joined by `-`, each beginning with a letter: what a constant
/// and a variable can be named from.
fn names_rust_items(id: &str) -> bool {
    id.split('-').all(|part| {
        part.starts_with(|c: char| c.is_ascii_lowercase())
            && part
                .chars()
                .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit())
    })
}

/// The constant a capability's bit is named by.
fn constant(id: &str) -> String {
    id.to_ascii_uppercase().replace('-', "_")
}

/// Write the features word's file ([`FEATURE_BITS_FILE`]) from the declaration at `declaration`
/// into `out_dir`, and tell cargo to run the build script again when the declaration changes. A
/// build script calls it and fails the build on [`Refused`].
pub fn emit_feature_bits(declaration: &Path, out_dir: &Path) -> Result<(), Refused> {
    println!("cargo:rerun-if-changed={}", declaration.display());
    let text = Declaration::read(declaration)?.feature_bits()?;
    let path = out_dir.join(FEATURE_BITS_FILE);
    fs::write(&path, format!("{FILE_HEADER}{text}")).map_err(|e| Refused::Io {
        path,
        why: e.to_string(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    const FIXTURE: &str = r#"
catalog_version = 1

[[capability]]
id = "event-ring"
observation_bit = 1

[[capability]]
id = "plain"

[[capability]]
id = "clock-source"
observation_bit = 0
"#;

    const FIXTURE_BITS: &str = r#"pub(super) const CLOCK_SOURCE: u64 = 1 << 0;
pub(super) const EVENT_RING: u64 = 1 << 1;

pub(super) const NAMES: [(u64, &str); 2] = [
    (CLOCK_SOURCE, "clock-source"),
    (EVENT_RING, "event-ring"),
];

/// The `features` word of the instruments the CALLING crate was built with: the bit of each
/// capability whose cargo feature is on in that crate (`cfg!` is read where the macro is
/// expanded). The list is the declaration's, so a crate states no list of its own.
#[macro_export]
macro_rules! built_feature_bits {
    () => {{
        // A crate that has no such feature reads it as off; the lint that asks for a feature
        // to be declared is for a typo, and each name here is the declaration's.
        let mut word = 0u64;
        #[allow(unexpected_cfgs)]
        let clock_source = cfg!(feature = "clock-source");
        if clock_source {
            word |= $crate::resource_snapshot::feature_bits::CLOCK_SOURCE;
        }
        #[allow(unexpected_cfgs)]
        let event_ring = cfg!(feature = "event-ring");
        if event_ring {
            word |= $crate::resource_snapshot::feature_bits::EVENT_RING;
        }
        word
    }};
}
"#;

    fn bits(text: &str) -> Result<String, Refused> {
        Declaration::parse(text)?.feature_bits()
    }

    fn tree_declaration() -> PathBuf {
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../deploy/wz-config.toml")
    }

    #[test]
    fn feature_bits_are_each_bit_in_order_with_its_name_and_the_macro() {
        // Red if the order were the declaration's and not the bits', or a line of the form moved.
        assert_eq!(bits(FIXTURE).as_deref(), Ok(FIXTURE_BITS));
    }

    #[test]
    fn feature_bits_of_no_capability_with_a_bit_are_an_empty_table() {
        let text = bits("[[capability]]\nid = \"plain\"\n").expect("made");
        assert!(
            text.starts_with("\npub(super) const NAMES: [(u64, &str); 0] = [\n];\n"),
            "{text}"
        );
        assert!(!text.contains("cfg!(feature"), "{text}");
        assert_eq!(bits("catalog_version = 1\n"), Ok(text));
    }

    #[test]
    fn feature_bits_refuse_two_capabilities_on_one_bit() {
        let two = format!("{FIXTURE}\n[[capability]]\nid = \"supervision\"\nobservation_bit = 1\n");
        assert_eq!(
            bits(&two),
            Err(Refused::BitTaken {
                bit: 1,
                first: "event-ring".to_string(),
                second: "supervision".to_string()
            })
        );
    }

    #[test]
    fn feature_bits_refuse_a_bit_outside_the_word_or_not_a_number() {
        for bit in ["64", "-1", "\"3\"", "1.0"] {
            let text = format!("[[capability]]\nid = \"a-b\"\nobservation_bit = {bit}\n");
            match bits(&text) {
                Err(Refused::Capability { which, why }) => {
                    assert_eq!(which, "a-b");
                    assert!(why.contains("no bit of the 64-bit features word"), "{why}");
                }
                other => panic!("observation_bit = {bit}: {other:?}"),
            }
        }
        assert!(bits("[[capability]]\nid = \"a\"\nobservation_bit = 63\n")
            .is_ok_and(|t| t.contains("pub(super) const A: u64 = 1 << 63;")));
    }

    #[test]
    fn feature_bits_refuse_an_id_that_names_no_rust_item() {
        for id in [
            "Clock-source",
            "clock_source",
            "2-clock",
            "clock--source",
            "",
            "clock-",
        ] {
            let text = format!("[[capability]]\nid = \"{id}\"\nobservation_bit = 0\n");
            match bits(&text) {
                Err(Refused::Capability { which, why }) => {
                    assert_eq!(which, id);
                    assert!(why.contains("names no Rust item"), "{why}");
                }
                other => panic!("id {id:?}: {other:?}"),
            }
        }
    }

    #[test]
    fn feature_bits_read_no_id_of_a_capability_without_a_bit() {
        // Red if every id were held to the form, as the tree's `transport_tls` would then refuse.
        let text = format!("{FIXTURE}\n[[capability]]\nid = \"transport_tls\"\n");
        assert_eq!(bits(&text).as_deref(), Ok(FIXTURE_BITS));
    }

    #[test]
    fn feature_bits_refuse_a_capability_with_no_id_and_a_declaration_of_another_shape() {
        assert_eq!(
            bits("[[capability]]\nobservation_bit = 0\n"),
            Err(Refused::Capability {
                which: "#0".to_string(),
                why: "has no string `id`".to_string()
            })
        );
        assert_eq!(
            bits("capability = [1]\n"),
            Err(Refused::Capability {
                which: "#0".to_string(),
                why: "is not a table".to_string()
            })
        );
        assert!(matches!(
            bits("capability = \"x\"\n"),
            Err(Refused::NotToml(_))
        ));
        assert!(matches!(bits("[[capability]\n"), Err(Refused::NotToml(_))));
    }

    #[test]
    fn emit_writes_the_header_and_the_features_word_into_out_dir() {
        let dir = std::env::temp_dir().join(format!("wz-decl-build-{}", std::process::id()));
        fs::create_dir_all(&dir).expect("made");
        let declaration = dir.join("wz-config.toml");
        fs::write(&declaration, FIXTURE).expect("written");
        let made = emit_feature_bits(&declaration, &dir);
        let written = fs::read_to_string(dir.join(FEATURE_BITS_FILE));
        let absent = emit_feature_bits(&dir.join("absent.toml"), &dir);
        fs::remove_dir_all(&dir).expect("removed");
        assert_eq!(made, Ok(()));
        assert_eq!(
            written.expect("read"),
            format!("{FILE_HEADER}{FIXTURE_BITS}")
        );
        // Red if a declaration that is not there made an empty file instead of failing the build.
        assert!(matches!(absent, Err(Refused::Io { .. })), "{absent:?}");
    }

    /// The Python emitter's file is this crate's text after its own preamble, byte for byte, read
    /// from the tree's declaration: the proof the emitter is held to before it is removed.
    #[test]
    fn feature_bits_of_the_tree_are_the_committed_file_after_its_preamble() {
        const PREAMBLE: &str = concat!(
            "// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR ",
            "LicenseRef-watching-zenoh-Commercial\n",
            "// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael\n",
            "//\n",
            "// GENERATED from deploy/wz-config.toml by scripts/lib/wz_config.py --emit rust-feature-bits.\n",
            "// Do not edit: `wz_config.py --check` fails when this file is stale.\n",
            "\n",
            "//! The bit each capability has in the `features` word of a resource snapshot, as the\n",
            "//! declaration assigns it (`observation_bit`). A bit is assigned once and never moved or reused.\n",
            "\n",
        );
        let committed = fs::read_to_string(
            Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("../wz-session-core/src/feature_bits_generated.rs"),
        )
        .expect("the committed file");
        let made = Declaration::read(&tree_declaration())
            .and_then(|d| d.feature_bits())
            .expect("the tree's declaration makes the features word");
        assert_eq!(committed, format!("{PREAMBLE}{made}"));
    }
}

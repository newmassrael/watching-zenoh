// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
//! The planner's part of a lane's key (`scripts/lib/runci_plan.py`, with the tables of
//! `scripts/lib/armed_oracle_census.py` it reads): the dispatch table, what each lane's hosted
//! job does for it, what a unit asks of a machine, and the units of `bx --checks ci`.
//!
//! The tables below are the Python modules' constants. Python reads them from the checkout the
//! planner runs from, never from the tree it plans, so they are constants here too; the test
//! `runci_plan_tables_match_the_python_modules` holds them to the modules of this checkout.

use std::collections::HashSet;
use std::path::Path;
use std::process::{Command, Stdio};
use std::sync::OnceLock;

use indexmap::IndexMap;

use crate::image_lock;
use wz_corpus::py::{self, J};
use wz_corpus::pyre::{self, Re};
use wz_corpus::shell::{parse_shell, ShellDefs, ShellParseError};
use wz_corpus::yaml::Y;

pub const HOSTED_WORKFLOWS: [&str; 3] = [
    ".github/workflows/ci.yml",
    ".github/workflows/nightly.yml",
    ".github/workflows/mutation.yml",
];
pub const SANDBOX: &str = "scripts/lib/netns-sandbox.sh";
pub const SANDBOX_CAPABILITY: &str = "userns-netns";
pub const RO_TREE_SANDBOX: &str = "scripts/lib/read-only-tree.sh";
pub const OFFLINE_BUILD_SANDBOX: &str = "scripts/lib/offline_build.py --build";
/// `GUARDED_LIB`: every test a guarded leg runs through cargo runs in the isolated network, a stack
/// made the same way, so a lane that runs a guarded leg, itself or through a script of its own that
/// sources this file, asks [`SANDBOX_CAPABILITY`].
pub const GUARDED_LIB: &str = "scripts/lib/guarded-test.sh";
/// `GUARDED_SCRIPTS`: the scripts other than the dispatch script that source [`GUARDED_LIB`].
pub const GUARDED_SCRIPTS: &[&str] = &["scripts/kit-lane.sh", "scripts/zephyr-passive-witness.sh"];
/// `DOOR_SOURCES`: where a test that enters a network can be.
pub const DOOR_SOURCES: &[&str] = &["crates/*/src/**/*.rs", "crates/*/tests/**/*.rs"];
/// `fixtures.NETWORK_CALL`: the call a door is.
pub const NETWORK_CALL: &str = "enter_network";

/// `GUARDED_TEST`.
fn guarded_test_re() -> &'static Re {
    static RE: OnceLock<Re> = OnceLock::new();
    RE.get_or_init(|| Re::new(r"\b_runci_guarded_test\b", pyre::NONE))
}

/// `_TEST_ARGS`: a selection of a test file (`wz_test_args <crate> <file> [<within>]`).
fn test_args_re() -> &'static Re {
    static RE: OnceLock<Re> = OnceLock::new();
    RE.get_or_init(|| {
        Re::new(
            r"\bwz_test_args\s+([\w-]+)\s+(\w+)(?:[ \t]+(\w+))?",
            pyre::NONE,
        )
    })
}

/// `_CARGO_TEST_CRATE`.
fn cargo_test_crate_re() -> &'static Re {
    static RE: OnceLock<Re> = OnceLock::new();
    RE.get_or_init(|| Re::new(r"\bcargo\s+test\b.*?\s-p\s+([\w-]+)", pyre::NONE))
}

/// `_LIB_FILTER`.
fn lib_filter_re() -> &'static Re {
    static RE: OnceLock<Re> = OnceLock::new();
    RE.get_or_init(|| Re::new(r"\s--lib\s+([\w:]+)", pyre::NONE))
}

/// `fixtures.NETWORK_DOOR`: a door as a test states it, the network and the test's function.
fn network_door_re() -> &'static Re {
    static RE: OnceLock<Re> = OnceLock::new();
    RE.get_or_init(|| {
        Re::new(
            r#"enter_network\(\s*"([^"]*)"\s*,\s*&\s*(?:[\w:]+::)?libtest_name!\(\s*(\w+)\s*\)"#,
            pyre::NONE,
        )
    })
}

/// `fixtures.NetworkDoor`: one test's door to a network, read from the source of the test.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NetworkDoor {
    pub network: String,
    /// The source, a path of the tree under `crates/<crate>/`.
    pub path: String,
    /// The test's function, which the door names (`libtest_name!`).
    pub test: String,
}

impl NetworkDoor {
    pub fn krate(&self) -> &str {
        self.path.split('/').nth(1).unwrap_or_default()
    }

    /// The file name without its last suffix, as `Path.stem` gives it.
    pub fn stem(&self) -> &str {
        let name = py::basename(&self.path);
        match name.rfind('.') {
            Some(at) if at > 0 => &name[..at],
            _ => name,
        }
    }

    /// The module path of a library source (`src/a/b.rs` is `a::b`); None for a source of an
    /// integration test target.
    pub fn module(&self) -> Option<String> {
        let parts: Vec<&str> = self.path.split('/').collect();
        if parts.len() < 4 || parts[2] != "src" {
            return None;
        }
        let mut module: Vec<&str> = parts[3..].to_vec();
        let last = module.len() - 1;
        module[last] = module[last].strip_suffix(".rs").unwrap_or(module[last]);
        if matches!(module[last], "lib" | "main" | "mod") {
            module.pop();
        }
        Some(module.join("::"))
    }
}

/// `fixtures._code`: the text without its comment lines.
fn door_code(text: &str) -> String {
    py::splitlines(text)
        .into_iter()
        .filter(|line| !py::lstrip(line).starts_with("//"))
        .collect::<Vec<_>>()
        .join("\n")
}

/// `fixtures.doors_in`: the doors the Rust sources `texts` (path to text) hold, by path.
pub fn doors_in(texts: &std::collections::BTreeMap<String, String>) -> Vec<NetworkDoor> {
    let mut out = vec![];
    for (path, text) in texts {
        if !(path.starts_with("crates/") && path.ends_with(".rs")) {
            continue;
        }
        for caps in network_door_re().finditer(&door_code(text)) {
            out.push(NetworkDoor {
                network: caps.g(1).to_string(),
                path: path.clone(),
                test: caps.g(2).to_string(),
            });
        }
    }
    out
}

/// `tree_doors`: the doors of a tree's Rust sources (`DOOR_SOURCES`).
pub fn tree_doors(tree: &wz_corpus::Corpus) -> Result<Vec<NetworkDoor>, String> {
    let matchers = DOOR_SOURCES
        .iter()
        .map(|p| wz_corpus::glob_regex(p))
        .collect::<Result<Vec<_>, _>>()?;
    let mut texts = std::collections::BTreeMap::new();
    for path in tree.entries().keys() {
        if matchers.iter().any(|m| m.fullmatch(path).is_some()) {
            if let Some(text) = tree.text(path).map_err(|e| e.to_string())? {
                if text.contains(NETWORK_CALL) {
                    texts.insert(path.clone(), text.to_string());
                }
            }
        }
    }
    Ok(doors_in(&texts))
}

/// `network_lane`: whether a lane's function runs a test one of `doors` lets into a network.
pub fn network_lane(body: &str, doors: &[NetworkDoor]) -> bool {
    let flat = body.replace("\\\n", " ");
    static WORD: OnceLock<Re> = OnceLock::new();
    let words: HashSet<String> = WORD
        .get_or_init(|| Re::new(r"\w+", pyre::NONE))
        .findall(&flat)
        .into_iter()
        .collect();
    let files: Vec<(String, String, String)> = test_args_re()
        .finditer(&flat)
        .iter()
        .map(|c| {
            (
                c.g(1).to_string(),
                c.g(2).to_string(),
                c.get(3).unwrap_or_default().to_string(),
            )
        })
        .collect();
    let libs: Vec<(String, String)> = flat
        .split('\n')
        .filter_map(|line| {
            let krate = cargo_test_crate_re().search(line)?;
            let lib = lib_filter_re().search(line)?;
            Some((krate.g(1).to_string(), lib.g(1).to_string()))
        })
        .collect();
    for door in doors {
        if words.contains(&door.test) {
            return true;
        }
        match door.module() {
            None => {
                if files.iter().any(|(krate, name, within)| {
                    krate == door.krate()
                        && name == door.stem()
                        && (within.is_empty() || door.test.contains(within.as_str()))
                }) {
                    return true;
                }
            }
            Some(module) => {
                if libs.iter().any(|(krate, f)| {
                    krate == door.krate()
                        && (format!("{module}::tests::{}", door.test).contains(f.as_str())
                            || format!("{module}::{}", door.test).contains(f.as_str()))
                }) {
                    return true;
                }
            }
        }
    }
    false
}
/// `KCONFIG_TOOL`: what a lane that runs the pinned Kconfig interpreter's provisioner asks: the
/// bx tool the same script installs, whose entry in bx.toml carries what making a venv takes.
pub const KCONFIG_TOOL: &str = "kconfiglib";

/// `KCONFIG_PROVISIONER`: a line of a lane's function that runs the provisioner and is no comment.
fn kconfig_provisioner_re() -> &'static Re {
    static RE: OnceLock<Re> = OnceLock::new();
    RE.get_or_init(|| {
        Re::new(
            r"^[ \t]*[^#\s].*\bscripts/provision-kconfiglib\.sh\b",
            pyre::M,
        )
    })
}
pub const BUILD_TUNING_PREFIX: &str = "CARGO_";
pub const EXCLUSIVE: &str = "run-ci-lane";

pub const JOB_ARMED_COMMANDS: &[(&str, &[&str])] = &[("C1cc", &["valgrind"]), ("C1p32", &["cc"])];

pub const LANE_COMMANDS: &[(&str, &[&str])] = &[
    ("0", &["actionlint", "shellcheck"]),
    ("C2m", &["arm-none-eabi-gcc"]),
    ("G", &["arm-none-eabi-gcc"]),
    ("Q", &["arm-none-eabi-gcc", "qemu-system-arm"]),
    (
        "Qa",
        &[
            "arm-none-eabi-ar",
            "arm-none-eabi-gcc",
            "as",
            "cc",
            "ld",
            "qemu-system-arm",
        ],
    ),
    ("Qz", &["qemu-system-arm"]),
    ("Qza", &["qemu-system-arm"]),
    ("Qzp", &["qemu-system-arm"]),
    ("Bc", &["cc", "python3"]),
    ("C1st", &["bwrap", "strace", "valgrind"]),
    ("C1sp", &["valgrind"]),
    ("E", &["clang"]),
    ("C1ob", &["ar", "as", "bwrap", "c++", "cc", "ld"]),
    ("Vcov", &["rustup"]),
    (
        "Vtsan",
        &["bwrap", "c++", "cc", "cmake", "llvm-symbolizer", "rustup"],
    ),
    (
        "Vasan",
        &["bwrap", "c++", "cc", "cmake", "llvm-symbolizer", "rustup"],
    ),
    ("Vmiri", &["rustup"]),
    ("C1bnl", &["c++", "cmake", "curl", "openssl"]),
];

pub const LANE_PACKAGES: &[(&str, &[&str])] = &[
    ("C1ob", &["libclang-dev"]),
    ("C1p32", &["gcc-multilib"]),
    ("Vtsan", &["libclang-dev"]),
    ("Vasan", &["libclang-dev"]),
    (
        "C1bnl",
        &[
            "libbz2-dev",
            "liblz4-dev",
            "libsnappy-dev",
            "libzstd-dev",
            "locales",
            "zlib1g-dev",
        ],
    ),
];

/// `LANE_TOOLS`: tools of bx.toml (`[tools.<name>]`) a lane asks by name that its function does
/// not say: a lane whose function runs the Kconfig provisioner asks its tool by
/// `KCONFIG_PROVISIONER`, and these lanes run it by another way (`scripts/verify.sh`).
pub const LANE_TOOLS: &[(&str, &[&str])] = &[
    ("C0det", &["jdk", "tlc"]),
    ("Vcov", &[KCONFIG_TOOL]),
    ("Vtsan", &[KCONFIG_TOOL]),
    ("Vasan", &[KCONFIG_TOOL]),
];

/// `LANE_MODULES`: kernel modules a lane fails without, which a run cannot load without the
/// privilege a build machine does not give it.
pub const LANE_MODULES: &[(&str, &[&str])] = &[("Z", &["vsock_loopback"])];

/// Lanes cut into parts: the env key the lane reads its part from, and the listing command.
pub const PARTED_LANES: &[(&str, &str, &[&str])] = &[
    (
        "Qzk",
        "WZ_QZK_PART",
        &["bash", "scripts/kit-lane.sh", "parts"],
    ),
    (
        "Cmut",
        "WZ_CMUT_PART",
        &[
            "python3",
            "scripts/lib/runci_plan.py",
            "--scope-parts",
            "deploy/mutation_ratchet.json",
        ],
    ),
    (
        "C1cs",
        "WZ_C1CS_PART",
        &["python3", "scripts/lib/capability_cost_gate.py", "--parts"],
    ),
    (
        "C0",
        "WZ_C0_PART",
        &["python3", "scripts/lib/runci_plan.py", "--leg-parts", "C0"],
    ),
    (
        "C0wv",
        "WZ_C0WV_PART",
        &[
            "python3",
            "scripts/lib/runci_plan.py",
            "--leg-parts",
            "C0wv",
        ],
    ),
    (
        "C1ay",
        "WZ_C1AY_PART",
        &[
            "python3",
            "scripts/lib/runci_plan.py",
            "--leg-parts",
            "C1ay",
        ],
    ),
    (
        "C1mc",
        "WZ_C1MC_PART",
        &[
            "python3",
            "scripts/lib/runci_plan.py",
            "--leg-parts",
            "C1mc",
        ],
    ),
    (
        "E19",
        "WZ_E19_PART",
        &["python3", "scripts/lib/runci_plan.py", "--leg-parts", "E19"],
    ),
    (
        "Z8",
        "WZ_Z8_PART",
        &["python3", "scripts/lib/z8_upstream_suite.py", "parts"],
    ),
    (
        "Z8c",
        "WZ_Z8C_PART",
        &[
            "python3",
            "scripts/lib/z8_upstream_suite.py",
            "parts",
            "--engine",
            "coop",
        ],
    ),
    (
        "C1bzr",
        "WZ_C1BZR_PART",
        &["python3", "scripts/lib/reduced_docs_gate.py", "parts"],
    ),
    (
        "C1bz",
        "WZ_C1BZ_PART",
        &[
            "python3",
            "scripts/lib/reduced_docs_gate.py",
            "parts",
            "--members",
        ],
    ),
    (
        "C1ef",
        "WZ_C1EF_PART",
        &["python3", "scripts/lib/each_feature.py", "parts"],
    ),
    (
        "FM",
        "WZ_FM_PART",
        &["python3", "scripts/lib/formal_units.py", "parts"],
    ),
    (
        "C1bnl",
        "WZ_C1BNL_PART",
        &[
            "python3",
            "scripts/lib/nondefault_legs.py",
            "parts",
            "--table",
            "scripts/lib/nondefault_test_legs.toml",
        ],
    ),
    (
        "Vasan",
        "WZ_VASAN_PART",
        &["python3", "scripts/lib/verify_plan.py", "--parts", "asan"],
    ),
    (
        "Vmiri",
        "WZ_VMIRI_PART",
        &["python3", "scripts/lib/verify_plan.py", "--parts", "miri"],
    ),
];

/// `LEG_PARTED`: the parted lanes whose parts are the components of their leg ledger.
pub const LEG_PARTED: &[&str] = &["C0", "C0wv", "C1ay", "C1mc", "E19"];

/// `INPUT_PARTED`: the parted lanes whose part (`<crate>.<feature>`, or `<crate>` for a lane of
/// [`CRATE_PARTED`]) reads less of the tree than the lane run whole
/// ([`crate::digest::Digester::analyse`]).
pub const INPUT_PARTED: &[&str] = &["C1bzr", "C1bz", "C1ef", "C1bnl", "FM", "Vasan", "Vmiri"];

/// `FEATURE_PART_SEP`: what parts a crate from its feature in a part of [`INPUT_PARTED`], and a
/// verification unit from its crate in a part of [`VERIFY_PARTED`]: a unit carries it
/// ([`is_unit_name`]), neither a crate's name nor a verification unit's ever holds it, and a
/// feature's name holds it only after the crate's.
pub const FEATURE_PART_SEP: char = '.';

/// `UNIT_NAME_MAX`: the longest unit name bx carries.
pub const UNIT_NAME_MAX: usize = 128;

/// `UNIT_NAME`: a unit's name as bx reads a set's declaration (bx-fleet
/// `declaration::is_unit_name`): a set with one name past these is refused whole, by bx-provision
/// as by the run.
pub fn is_unit_name(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= UNIT_NAME_MAX
        && name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '-' | '.' | ':'))
}

/// `CRATE_PARTED`: the lanes of [`INPUT_PARTED`] whose part is a member alone (`<crate>`), which
/// reads the crate's closure and every source of the crate.
pub const CRATE_PARTED: &[&str] = &["C1bz", "C1ef"];

/// `LEG_TABLE_PARTED`: the lanes of [`INPUT_PARTED`] whose part is one leg of the table of legs
/// they run ([`crate::row_table::leg_part`]): its key reads the leg's package closure and the
/// leg's rows alone, so a change runs the legs whose inputs it moved.
pub const LEG_TABLE_PARTED: &[&str] = &["C1bnl"];

/// `PRODUCT_PARTED`: the lanes of [`INPUT_PARTED`] whose parts are the units of a product of
/// bx.toml (bx docs/rfc/0105), by the action that makes it: the planner lists them from the product
/// ([`crate::formal_units`]), and a part's key reads what the product says its unit reads.
pub const PRODUCT_PARTED: &[(&str, &str)] = &[("FM", "formal-units")];

/// `VERIFY_PARTED`: the lanes of [`INPUT_PARTED`] whose parts are the units of
/// `scripts/lib/verify_plan.py` (`<unit>.<crate>`) and the lane's legs of programs: a unit's key
/// reads a test build of its crate, a leg's the packages the lane's entry declares.
pub const VERIFY_PARTED: &[&str] = &["Vasan", "Vmiri"];

/// The action whose product parts `lane`, if it is a lane of [`PRODUCT_PARTED`].
pub fn product_of(lane: &str) -> Option<&'static str> {
    PRODUCT_PARTED
        .iter()
        .find(|(l, _)| *l == lane)
        .map(|(_, action)| *action)
}

/// One `_runci_leg` statement: its first and last line, its name and its `--after` legs.
type LegStatement = (usize, usize, String, Vec<String>);

/// `leg_statements`: each `_runci_leg` statement of a lane body, continuation lines joined.
pub fn leg_statements(body: &str) -> Vec<LegStatement> {
    static START: OnceLock<Re> = OnceLock::new();
    let start = START.get_or_init(|| Re::new(r"^\s*_runci_leg\s", pyre::NONE));
    let lines: Vec<&str> = body.split('\n').collect();
    let mut out = Vec::new();
    let mut i = 0;
    while i < lines.len() {
        if start.match_(lines[i]).is_none() {
            i += 1;
            continue;
        }
        let mut j = i;
        while py::rstrip(lines[j]).ends_with('\\') && j + 1 < lines.len() {
            j += 1;
        }
        let joined = lines[i..=j]
            .iter()
            .map(|l| py::rstrip(l).trim_end_matches('\\'))
            .collect::<Vec<_>>()
            .join(" ");
        let words: Vec<&str> = joined.split_whitespace().collect();
        let name = words.get(1).map(|w| w.to_string()).unwrap_or_default();
        let deps = if words.len() > 3 && words[2] == "--after" {
            words[3]
                .split(',')
                .filter(|d| !d.is_empty())
                .map(str::to_string)
                .collect()
        } else {
            vec![]
        };
        out.push((i, j, name, deps));
        i = j + 1;
    }
    out
}

/// `leg_parts`: the legs joined by `--after`, each part named by its first leg, in order.
pub fn leg_parts(body: &str) -> IndexMap<String, Vec<String>> {
    let legs = leg_statements(body);
    let mut parent: IndexMap<String, String> = IndexMap::new();
    fn find(parent: &mut IndexMap<String, String>, x: &str) -> String {
        let mut x = x.to_string();
        while parent[&x] != x {
            let up = parent[&parent[&x]].clone();
            parent.insert(x.clone(), up.clone());
            x = up;
        }
        x
    }
    for (_, _, name, deps) in &legs {
        parent.entry(name.clone()).or_insert_with(|| name.clone());
        for d in deps {
            if parent.contains_key(d) {
                let a = find(&mut parent, name);
                let b = find(&mut parent, d);
                if a != b {
                    parent.insert(a, b);
                }
            }
        }
    }
    let mut parts: IndexMap<String, Vec<String>> = IndexMap::new();
    let mut named: IndexMap<String, String> = IndexMap::new();
    for (_, _, name, _) in &legs {
        let root = find(&mut parent, name);
        let first = named.entry(root).or_insert_with(|| name.clone()).clone();
        let members = parts.entry(first).or_default();
        if !members.contains(name) {
            members.push(name.clone());
        }
    }
    parts
}

/// `leg_slice`: the lane body less every leg statement of another part; Err for no such part.
pub fn leg_slice(body: &str, part: &str) -> Result<String, String> {
    let parts = leg_parts(body);
    let Some(keep) = parts.get(part) else {
        return Err(format!("no part {part} among the legs of the lane"));
    };
    let mut drop: HashSet<usize> = HashSet::new();
    for (i, j, name, _) in leg_statements(body) {
        if !keep.contains(&name) {
            drop.extend(i..=j);
        }
    }
    Ok(body
        .split('\n')
        .enumerate()
        .filter(|(n, _)| !drop.contains(n))
        .map(|(_, l)| l)
        .collect::<Vec<_>>()
        .join("\n"))
}

/// A row of `CENSUS_ROWS`: the flag, the test file and its oracles, each (kind, name).
pub type CensusRow = (
    &'static str,
    &'static str,
    &'static [(&'static str, &'static str)],
);

/// `armed_oracle_census.ROWS`: flag -> (test file, oracles of (kind, name)).
pub const CENSUS_ROWS: &[CensusRow] = &[
    (
        "WZ_TCPDUMP_REQUIRE",
        "bsd_af_tcpdump_adjudicator.rs",
        &[("program", "tcpdump")],
    ),
    (
        "WZ_DLT_HEADER_REQUIRE",
        "pcap_dlt_header_adjudicator.rs",
        &[("file", "/usr/include/pcap/dlt.h")],
    ),
    (
        "WZ_PROTO_REGISTRY_REQUIRE",
        "ip_protocol_opinion_split.rs",
        &[("file", "/etc/protocols"), ("program", "tcpdump")],
    ),
    (
        "WZ_PROTOC_REQUIRE",
        "proto_door_protoc_oracle.rs",
        &[
            ("program", "protoc"),
            ("file", "/usr/include/google/protobuf/descriptor.proto"),
        ],
    ),
    (
        "WZ_DEPLOY_REPORT_REQUIRE",
        "wz-session-core/tests/system/files/session_slot_pool_deploy.rs",
        &[("program", "python3"), ("python-module", "yaml")],
    ),
    (
        "WZ_NANOPB_REFERENCE_REQUIRE",
        "wz-capture/src/proto_nanopb_tests.rs",
        &[
            ("program", "python3"),
            ("python-module", "ensurepip"),
            ("file", "/usr/include/google/protobuf/descriptor.proto"),
        ],
    ),
];

/// `armed_oracle_census.PROVIDED_BY`.
pub const PROVIDED_BY: &[((&str, &str), &str)] = &[
    (("file", "/usr/include/pcap/dlt.h"), "libpcap-dev"),
    (("file", "/etc/protocols"), "netbase"),
    (
        ("file", "/usr/include/google/protobuf/descriptor.proto"),
        "libprotobuf-dev",
    ),
    (("python-module", "yaml"), "python3-yaml"),
    (("python-module", "ensurepip"), "python3-venv"),
];

/// A table of lane -> words, as a dict.
pub type Table = IndexMap<String, Vec<String>>;
/// A parted-lanes table: lane -> (key, argv).
pub type Parted = IndexMap<String, (String, Vec<String>)>;

pub fn table(rows: &[(&str, &[&str])]) -> Table {
    rows.iter()
        .map(|(l, w)| (l.to_string(), w.iter().map(|s| s.to_string()).collect()))
        .collect()
}

pub fn parted_lanes() -> Parted {
    PARTED_LANES
        .iter()
        .map(|(l, k, argv)| {
            (
                l.to_string(),
                (k.to_string(), argv.iter().map(|s| s.to_string()).collect()),
            )
        })
        .collect()
}

/// `lane_commands()`: each lane's job-armed commands and its own refusals, sorted.
pub fn lane_commands() -> Table {
    let mut out: IndexMap<String, std::collections::BTreeSet<String>> = IndexMap::new();
    for rows in [JOB_ARMED_COMMANDS, LANE_COMMANDS] {
        for (lane, progs) in rows {
            out.entry(lane.to_string())
                .or_default()
                .extend(progs.iter().map(|s| s.to_string()));
        }
    }
    out.into_iter()
        .map(|(l, s)| (l, s.into_iter().collect()))
        .collect()
}

/// `DISPATCH`.
pub fn dispatch_re() -> &'static Re {
    static RE: OnceLock<Re> = OnceLock::new();
    RE.get_or_init(|| {
        Re::new(
            r"^run_layer ([A-Za-z0-9]+) (layer_[a-z0-9_]+) \|\| overall=1$",
            pyre::M,
        )
    })
}

/// The dispatch script split by the shell reader (`lane_digest._parse_shell`): its dispatch lines
/// are left out of the code outside its functions, since each lane's key holds its own line.
pub fn parse_runci(text: &str) -> Result<ShellDefs, ShellParseError> {
    let mut defs = parse_shell(text)?;
    defs.top = dispatch_re().sub_str(&defs.top, "");
    Ok(defs)
}

/// `lanes(text)`.
pub fn lanes(text: &str) -> Result<Vec<String>, String> {
    let ids: Vec<String> = dispatch_re()
        .finditer(text)
        .iter()
        .map(|m| m.g(1).to_string())
        .collect();
    if ids.is_empty() {
        return Err(
            "no `run_layer <id> layer_<fn> || overall=1` line in the dispatch table".into(),
        );
    }
    let mut seen = std::collections::BTreeSet::new();
    let twice: std::collections::BTreeSet<&String> =
        ids.iter().filter(|i| !seen.insert(*i)).collect();
    if !twice.is_empty() {
        return Err(format!(
            "lane id(s) registered twice: {}",
            twice.into_iter().cloned().collect::<Vec<_>>().join(", ")
        ));
    }
    Ok(ids)
}

/// `lane_bodies(text)`: each lane's function up to the first `}` in column 0.
pub fn lane_bodies(text: &str) -> IndexMap<String, String> {
    let mut out = IndexMap::new();
    for m in dispatch_re().finditer(text) {
        let body = Re::new(
            &format!(r"^{}\(\) \{{\n(.*?)^\}}", pyre::escape(m.g(2))),
            pyre::MS,
        );
        out.insert(
            m.g(1).to_string(),
            body.search(text)
                .map(|b| b.g(1).to_string())
                .unwrap_or_default(),
        );
    }
    out
}

/// What one unit asks of a machine.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Asks {
    pub needs: Vec<String>,
    pub packages: Vec<String>,
    pub capabilities: Vec<String>,
    pub tools: Vec<String>,
    pub modules: Vec<String>,
}

/// `census.armings(text)`.
fn armings(text: &str) -> std::collections::BTreeSet<String> {
    static RE: OnceLock<Re> = OnceLock::new();
    RE.get_or_init(|| {
        Re::new(
            r"\b(WZ_[A-Z0-9_]*REQUIRE[A-Z0-9_]*)=1\s+cargo\b",
            pyre::NONE,
        )
    })
    .findall(text)
    .into_iter()
    .collect()
}

/// `census.requirements(flag)`; a flag no row names is the KeyError the Python raises.
fn requirements(flag: &str) -> Result<(Vec<String>, Vec<String>), String> {
    let (_, _, oracles) = CENSUS_ROWS
        .iter()
        .find(|(f, _, _)| *f == flag)
        .ok_or_else(|| format!("KeyError: {}", py::py_repr_str(flag)))?;
    let commands = oracles
        .iter()
        .filter(|(k, _)| *k == "program")
        .map(|(_, n)| n.to_string())
        .collect();
    let mut packages = vec![];
    for (kind, name) in oracles.iter().filter(|(k, _)| *k != "program") {
        let pkg = PROVIDED_BY
            .iter()
            .find(|((k, n), _)| k == kind && n == name)
            .ok_or_else(|| {
                format!(
                    "KeyError: ({}, {})",
                    py::py_repr_str(kind),
                    py::py_repr_str(name)
                )
            })?;
        packages.push(pkg.1.to_string());
    }
    Ok((commands, packages))
}

/// `lane_asks`.
pub fn lane_asks(
    text: &str,
    tables: &LaneTables,
    doors: &[NetworkDoor],
) -> Result<IndexMap<String, Asks>, String> {
    let given = |table: &Table, lane: &str| -> std::collections::BTreeSet<String> {
        table.get(lane).into_iter().flatten().cloned().collect()
    };
    let mut out = IndexMap::new();
    for (lane, body) in lane_bodies(text) {
        let mut needs = given(&tables.commands, &lane);
        let mut packages = given(&tables.packages, &lane);
        let mut tools = given(&tables.tools, &lane);
        let modules = given(&tables.modules, &lane);
        for flag in armings(&body) {
            // A tree read beside this one (a base, an older commit's digest) may arm a flag the
            // census has since dropped: the arming itself is the need, as in the Python.
            if !CENSUS_ROWS.iter().any(|(f, _, _)| *f == flag) {
                needs.insert(format!(
                    "{flag} (armed, and no row of armed_oracle_census.py names its oracles)"
                ));
                continue;
            }
            let (progs, pkgs) = requirements(&flag)?;
            needs.extend(progs);
            packages.extend(pkgs);
        }
        if kconfig_provisioner_re().search(&body).is_some() {
            tools.insert(KCONFIG_TOOL.to_string());
        }
        let sandboxed = body.contains(SANDBOX)
            || body.contains(RO_TREE_SANDBOX)
            || body.contains(OFFLINE_BUILD_SANDBOX)
            || network_lane(&body, doors)
            || guarded_test_re().search(&body).is_some()
            || GUARDED_SCRIPTS.iter().any(|s| body.contains(s));
        let capabilities = if sandboxed {
            vec![SANDBOX_CAPABILITY.to_string()]
        } else {
            vec![]
        };
        out.insert(
            lane,
            Asks {
                needs: needs.into_iter().collect(),
                packages: packages.into_iter().collect(),
                capabilities,
                tools: tools.into_iter().collect(),
                modules: modules.into_iter().collect(),
            },
        );
    }
    Ok(out)
}

/// An env as the hosted job gives it: ordered keys to the words a runner hands the step.
pub type Env = IndexMap<String, String>;

/// What the hosted job does for one lane.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Hosted {
    pub env: Env,
    pub prep: Vec<(Env, Vec<String>)>,
    /// The job runs in the build image (its `container:` is [`IMAGE_CONTAINER`]).
    pub image: bool,
}

/// `IMAGE_CONTAINER`: the expression a hosted job that runs in the build image gives `container:`.
pub const IMAGE_CONTAINER: &str = "needs.image.outputs.container";

/// `tree_image(bx)`: the `image` of the plan line of a unit that runs in the build image, the
/// `[image]` of the text of bx.toml; none when it declares none.
pub fn tree_image(bx: &str) -> Result<Option<J>, String> {
    if !Re::new(r"^\[image\][ \t]*$", pyre::M).is_match(bx) {
        return Ok(None);
    }
    let decl = image_lock::image_decl(bx)?;
    Ok(Some(J::Dict(vec![
        ("lock".into(), J::s(decl.lock)),
        ("select".into(), J::strs(decl.select)),
        ("repository".into(), J::s(decl.repository)),
    ])))
}

fn env_eq(a: &Env, b: &Env) -> bool {
    a.len() == b.len() && a.iter().all(|(k, v)| b.get(k) == Some(v))
}

fn prep_contains(prep: &[(Env, Vec<String>)], p: &(Env, Vec<String>)) -> bool {
    prep.iter().any(|q| env_eq(&q.0, &p.0) && q.1 == p.1)
}

/// `text(value)` of `_carried`.
fn carried_text(value: &Y) -> String {
    match value {
        Y::Bool(b) => if *b { "true" } else { "false" }.to_string(),
        other => other.py_str(),
    }
}

/// `{**a, **b}` of YAML mappings, keys written with `str()`.
fn merged(maps: &[Option<&Y>]) -> Vec<(String, Y)> {
    let mut out: Vec<(String, Y)> = vec![];
    for m in maps.iter().flatten() {
        if let Y::Map(items) = m {
            for (k, v) in items {
                let key = k.py_str();
                if let Some(slot) = out.iter_mut().find(|(have, _)| *have == key) {
                    slot.1 = v.clone();
                } else {
                    out.push((key, v.clone()));
                }
            }
        }
    }
    out
}

/// `_carried`: the keys of a hosted env a unit carries.
fn carried(env: &[(String, Y)]) -> Env {
    let mut out: Env = env
        .iter()
        .filter(|(k, v)| !k.starts_with(BUILD_TUNING_PREFIX) && !carried_text(v).contains("${{"))
        .map(|(k, v)| (k.clone(), carried_text(v)))
        .collect();
    for (k, v) in env {
        let t = carried_text(v);
        if t.contains("${{") && t.contains("matrix.") {
            out.shift_remove(&format!("{k}S"));
        }
    }
    out
}

fn or_empty(v: Option<&Y>) -> Option<&Y> {
    v.filter(|y| y.truthy())
}

fn steps(job: &Y) -> Vec<&Y> {
    match or_empty(job.get("steps")) {
        Some(Y::List(items)) => items.iter().collect(),
        _ => vec![],
    }
}

fn jobs(workflow: &Y) -> Vec<&Y> {
    match or_empty(workflow.get("jobs")) {
        Some(Y::Map(items)) => items.iter().map(|(_, v)| v).collect(),
        _ => vec![],
    }
}

fn run_text(step: &Y) -> String {
    match or_empty(step.get("run")) {
        Some(v) => v.py_str(),
        None => String::new(),
    }
}

fn artifact_named(step: &Y, action: &str) -> Option<String> {
    let uses = or_empty(step.get("uses"))
        .map(Y::py_str)
        .unwrap_or_default();
    if uses.split('@').next() != Some(action) {
        return None;
    }
    match or_empty(step.get("with")).and_then(|w| w.get("name")) {
        None | Some(Y::Null) => None,
        Some(name) => Some(name.py_str()),
    }
}

fn prep_re() -> &'static Re {
    static RE: OnceLock<Re> = OnceLock::new();
    RE.get_or_init(|| {
        Re::new(
            r"^bash (scripts/(?:build|install|provision)-[\w.-]+\.sh)((?: [\w.=-]+)*)$",
            pyre::NONE,
        )
    })
}

fn lane_re() -> &'static Re {
    static RE: OnceLock<Re> = OnceLock::new();
    RE.get_or_init(|| {
        Re::new(
            r"^bash scripts/run-ci\.sh --layer ([A-Za-z0-9]+)$",
            pyre::NONE,
        )
    })
}

fn prep_line(m: &pyre::Caps) -> Vec<String> {
    let mut argv = vec![m.g(1).to_string()];
    argv.extend(py::split_ws(m.g(2)).into_iter().map(str::to_string));
    argv
}

fn artifact_provisioning(workflows: &[Y]) -> IndexMap<String, Vec<(Env, Vec<String>)>> {
    let mut produced: IndexMap<String, Vec<(Env, Vec<String>)>> = IndexMap::new();
    for workflow in workflows {
        let top = or_empty(workflow.get("env"));
        for job in jobs(workflow) {
            let job_env = or_empty(job.get("env"));
            let mut prep: Vec<(Env, Vec<String>)> = vec![];
            for step in steps(job) {
                if let Some(name) = artifact_named(step, "actions/upload-artifact") {
                    let list = produced.entry(name).or_default();
                    for p in &prep {
                        if !prep_contains(list, p) {
                            list.push(p.clone());
                        }
                    }
                    continue;
                }
                let env = carried(&merged(&[top, job_env, or_empty(step.get("env"))]));
                for raw in py::splitlines(&run_text(step)) {
                    if let Some(m) = prep_re().match_(py::strip(raw)) {
                        prep.push((env.clone(), prep_line(&m)));
                    }
                }
            }
        }
    }
    produced
}

/// `hosted_runs(workflows)`; a lane run in the build image by one job and on the runner by another
/// is refused.
pub fn hosted_runs(workflows: &[Y]) -> Result<IndexMap<String, Hosted>, String> {
    let mut found: IndexMap<String, Vec<Hosted>> = IndexMap::new();
    let produced = artifact_provisioning(workflows);
    for workflow in workflows {
        let top = or_empty(workflow.get("env"));
        for job in jobs(workflow) {
            let job_env = or_empty(job.get("env"));
            let image = or_empty(job.get("container"))
                .is_some_and(|c| c.py_str().contains(IMAGE_CONTAINER));
            let mut prep: Vec<(Env, Vec<String>)> = vec![];
            for step in steps(job) {
                if let Some(taken) = artifact_named(step, "actions/download-artifact") {
                    for p in produced.get(&taken).into_iter().flatten() {
                        if !prep_contains(&prep, p) {
                            prep.push(p.clone());
                        }
                    }
                    continue;
                }
                let env = carried(&merged(&[top, job_env, or_empty(step.get("env"))]));
                for raw in py::splitlines(&run_text(step)) {
                    let line = py::strip(raw);
                    if line.is_empty() || line.starts_with('#') {
                        continue;
                    }
                    if let Some(m) = prep_re().match_(line) {
                        prep.push((env.clone(), prep_line(&m)));
                        continue;
                    }
                    if let Some(m) = lane_re().match_(line) {
                        found.entry(m.g(1).to_string()).or_default().push(Hosted {
                            env: env.clone(),
                            prep: prep.clone(),
                            image,
                        });
                    }
                }
            }
        }
    }
    let mut out = IndexMap::new();
    for (lane, runs) in found {
        let env: Env = runs[0]
            .env
            .iter()
            .filter(|(k, v)| runs[1..].iter().all(|r| r.env.get(*k) == Some(*v)))
            .map(|(k, v)| (k.clone(), v.clone()))
            .collect();
        let mut prep = vec![];
        for run in &runs {
            for p in &run.prep {
                if !prep_contains(&prep, p) {
                    prep.push(p.clone());
                }
            }
        }
        let image = runs[0].image;
        if runs.iter().any(|r| r.image != image) {
            return Err(format!(
                "lane {lane} runs in the build image in one hosted job and on the runner in \
                 another; a unit runs in one of them"
            ));
        }
        out.insert(lane, Hosted { env, prep, image });
    }
    Ok(out)
}

/// The variable that names, to a copy of the tree with no checkout of its own, the checkout whose
/// artifact directory holds the copy's build of its gates (`scripts/wz-verify.sh`).
pub const BUILD_CHECKOUT: &str = "WZ_VERIFY_BUILD_CHECKOUT";

/// `_part_lines`: the words of each line `argv` lists a part on, the part's name first, run from
/// `cwd`; `build_checkout`, when `cwd` is a copy of the tree, is the checkout named to it as
/// [`BUILD_CHECKOUT`].
fn part_lines(
    lane: &str,
    argv: &[String],
    cwd: &Path,
    build_checkout: Option<&Path>,
) -> Result<Vec<Vec<String>>, PlanError> {
    use PlanError::Refused;
    let shown = argv.join(" ");
    let mut command = Command::new(&argv[0]);
    command
        .args(&argv[1..])
        .current_dir(cwd)
        .stdin(Stdio::null());
    if let Some(checkout) = build_checkout {
        command.env(BUILD_CHECKOUT, checkout);
    }
    let done = command
        .output()
        .map_err(|e| PlanError::Uncaught(format!("{}: {e}", argv[0])))?;
    let stdout = py::universal_newlines(&String::from_utf8_lossy(&done.stdout));
    if !done.status.success() {
        let stderr = py::universal_newlines(&String::from_utf8_lossy(&done.stderr));
        let said = py::strip(if stderr.is_empty() { &stdout } else { &stderr }).to_string();
        let rc = done
            .status
            .code()
            .map(|c| c.to_string())
            .unwrap_or_else(|| "-1".into());
        return Err(Refused(format!(
            "lane {lane}: `{shown}` failed (rc={rc}): {said}"
        )));
    }
    let lines: Vec<Vec<String>> = py::splitlines(&stdout)
        .into_iter()
        .filter(|l| !py::strip(l).is_empty())
        .map(|l| py::split_ws(l).into_iter().map(str::to_string).collect())
        .collect();
    let names: Vec<&String> = lines.iter().map(|words| &words[0]).collect();
    if names.is_empty() {
        return Err(Refused(format!(
            "lane {lane}: `{shown}` lists no part, and a lane with none is not planned"
        )));
    }
    let twice: std::collections::BTreeSet<&String> = names
        .iter()
        .filter(|n| names.iter().filter(|m| m == n).count() > 1)
        .copied()
        .collect();
    if !twice.is_empty() {
        return Err(Refused(format!(
            "lane {lane}: `{shown}` names part(s) twice: {}",
            twice.into_iter().cloned().collect::<Vec<_>>().join(", ")
        )));
    }
    static PART: OnceLock<Re> = OnceLock::new();
    let part_re = PART.get_or_init(|| Re::new(r"^[A-Za-z0-9][A-Za-z0-9._-]*$", pyre::NONE));
    let bad: Vec<&String> = names
        .iter()
        .filter(|n| part_re.match_(n).is_none())
        .copied()
        .collect();
    if !bad.is_empty() {
        return Err(Refused(format!(
            "lane {lane}: `{shown}` names part(s) a unit cannot carry: {}",
            bad.into_iter().cloned().collect::<Vec<_>>().join(", ")
        )));
    }
    Ok(lines)
}

/// `read_parts`: the names of the parts `argv` lists, in its order, run as [`part_lines`] runs it.
pub fn read_parts(
    lane: &str,
    argv: &[String],
    cwd: &Path,
    build_checkout: Option<&Path>,
) -> Result<Vec<String>, PlanError> {
    let lines = part_lines(lane, argv, cwd, build_checkout)?;
    Ok(lines
        .into_iter()
        .filter_map(|words| words.into_iter().next())
        .collect())
}

/// The parts of a lane of [`PRODUCT_PARTED`], and the GB of each that its line names.
type SizedParts = (Vec<String>, IndexMap<String, i64>);

/// `read_sized_parts`: the parts of a lane of [`PRODUCT_PARTED`] in its lister's order, and the GB
/// of each that the second word of its line names; refused for one that is no whole GB.
fn read_sized_parts(
    lane: &str,
    argv: &[String],
    cwd: &Path,
    build_checkout: Option<&Path>,
) -> Result<SizedParts, PlanError> {
    let mut names = vec![];
    let mut mem = IndexMap::new();
    for words in part_lines(lane, argv, cwd, build_checkout)? {
        if let Some(word) = words.get(1) {
            let whole = !word.starts_with('0') && word.bytes().all(|b| b.is_ascii_digit());
            let Some(gb) = word.parse::<i64>().ok().filter(|_| whole) else {
                return Err(PlanError::Refused(format!(
                    "lane {lane}: `{}` gives part {} the memory '{word}', which is no whole GB",
                    argv.join(" "),
                    words[0]
                )));
            };
            mem.insert(words[0].clone(), gb);
        }
        names.push(words[0].clone());
    }
    Ok((names, mem))
}

/// `part_resources`: what a part is granted of its lane's declared (parallelism, mem_gb): its own
/// `mem_gb` where its product says one, and nothing where the lane declares nothing.
pub fn part_resources(declared: Option<(i64, i64)>, mem_gb: Option<i64>) -> Option<(i64, i64)> {
    declared.map(|(parallelism, lane_gb)| (parallelism, mem_gb.unwrap_or(lane_gb)))
}

/// `unit(lane, asks, part, resources, image)`: one plan line, its keys in the Python's order;
/// `resources` is the lane's declared (parallelism, mem_gb), which bx grants the unit, and `image`
/// the tree's ([`tree_image`]) for a lane whose hosted job runs in the build image.
pub fn unit(
    lane: &str,
    asks: &Asks,
    part: Option<&str>,
    resources: Option<(i64, i64)>,
    image: Option<&J>,
) -> J {
    let mut argv = vec![
        "python3".to_string(),
        "scripts/lib/runci_plan.py".into(),
        "--layer".into(),
        lane.to_string(),
    ];
    if let Some(p) = part {
        argv.push("--part".into());
        argv.push(p.to_string());
    }
    let mut u = J::Dict(vec![
        (
            "name".into(),
            J::s(match part {
                None => lane.to_string(),
                Some(p) => format!("{lane}:{p}"),
            }),
        ),
        ("argv".into(), J::strs(argv)),
        ("exclusive".into(), J::strs([EXCLUSIVE])),
    ]);
    for (key, words) in [
        ("needs", &asks.needs),
        ("packages", &asks.packages),
        ("capabilities", &asks.capabilities),
        ("tools", &asks.tools),
        ("modules", &asks.modules),
    ] {
        if !words.is_empty() {
            u.set(key, J::strs(words.clone()));
        }
    }
    if let Some((parallelism, mem_gb)) = resources {
        u.set("parallelism", J::Int(parallelism));
        u.set("mem_gb", J::Int(mem_gb));
    }
    if let Some(image) = image {
        u.set("image", image.clone());
    }
    u
}

/// Why a plan was not made: a ValueError the caller turns into its refusal, or an exception
/// the Python lets through (a KeyError of the census, a listing that cannot start).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PlanError {
    Refused(String),
    Uncaught(String),
}

/// The lane tables a plan reads: `LANE_COMMANDS` with the census, `LANE_PACKAGES`,
/// `LANE_TOOLS`, `LANE_MODULES` and `PARTED_LANES` ([`LaneTables::planner`]), or a selftest's.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct LaneTables {
    pub commands: Table,
    pub packages: Table,
    pub tools: Table,
    pub modules: Table,
    pub parted: Parted,
    /// `resources_by_lane`: the (parallelism, mem_gb) the tree's declaration gives each lane's
    /// units; none in the planner's own tables, which hold no declaration.
    pub resources: IndexMap<String, (i64, i64)>,
    /// `parts`: the parts a caller already read for a lane of `parted`, whose lister is then not
    /// run (a lane of [`PRODUCT_PARTED`], listed from its product).
    pub listed: IndexMap<String, Vec<String>>,
    /// `mem_by_part`: the GB of the parts of each lane of `listed` whose product says them, which
    /// take the place of the lane's ([`part_resources`]).
    pub mem_by_part: IndexMap<String, IndexMap<String, i64>>,
    /// `image`: the tree's ([`tree_image`]), which the unit of a lane whose hosted job runs in the
    /// build image names; none in the planner's own tables, which read no bx.toml.
    pub image: Option<J>,
}

impl LaneTables {
    /// The planner's own: what every reader of what a lane asks reads it from.
    pub fn planner() -> LaneTables {
        LaneTables {
            commands: lane_commands(),
            packages: table(LANE_PACKAGES),
            tools: table(LANE_TOOLS),
            modules: table(LANE_MODULES),
            parted: parted_lanes(),
            resources: IndexMap::new(),
            listed: IndexMap::new(),
            mem_by_part: IndexMap::new(),
            image: None,
        }
    }
}

/// `plan(text, None, hosted, ..)` with `tables`, the parts listed from `cwd` (and
/// `build_checkout`, as [`read_parts`] takes it).
pub fn plan(
    text: &str,
    hosted: &IndexMap<String, Hosted>,
    tables: &LaneTables,
    cwd: &Path,
    build_checkout: Option<&Path>,
    doors: &[NetworkDoor],
) -> Result<Vec<J>, PlanError> {
    use PlanError::Refused;
    let LaneTables {
        commands,
        packages: packages_by_lane,
        tools: tools_by_lane,
        modules: modules_by_lane,
        parted,
        resources,
        listed,
        mem_by_part,
        image,
    } = tables;
    let ids = lanes(text).map_err(Refused)?;
    let unwired: Vec<&String> = ids.iter().filter(|i| !hosted.contains_key(*i)).collect();
    if !unwired.is_empty() {
        return Err(Refused(format!(
            "lane(s) no step of {} runs: {}",
            HOSTED_WORKFLOWS.join(" or "),
            unwired.into_iter().cloned().collect::<Vec<_>>().join(", ")
        )));
    }
    let stale: std::collections::BTreeSet<&String> = commands
        .keys()
        .chain(packages_by_lane.keys())
        .chain(tools_by_lane.keys())
        .chain(modules_by_lane.keys())
        .chain(parted.keys())
        .filter(|l| !ids.contains(l))
        .collect();
    if !stale.is_empty() {
        return Err(Refused(format!(
            "a lane table of this planner names lane(s) the dispatch table no longer has: {}",
            stale.into_iter().cloned().collect::<Vec<_>>().join(", ")
        )));
    }
    let bodies = lane_bodies(text);
    let mut deaf: Vec<&String> = parted
        .iter()
        .filter(|(lane, (key, _))| !bodies[*lane].contains(&format!("${{{key}")))
        .map(|(l, _)| l)
        .collect();
    deaf.sort();
    if !deaf.is_empty() {
        return Err(Refused(format!(
            "lane(s) whose function never reads its part key, so that every part's unit would run the whole lane: {}",
            deaf.into_iter().cloned().collect::<Vec<_>>().join(", ")
        )));
    }
    let imaged: Vec<&String> = ids.iter().filter(|i| hosted[*i].image).collect();
    if !imaged.is_empty() && image.is_none() {
        return Err(Refused(format!(
            "lane(s) whose hosted job runs in the build image, and the tree declares no [image] \
             for their units to name: {}",
            imaged.into_iter().cloned().collect::<Vec<_>>().join(", ")
        )));
    }
    let asks = lane_asks(text, tables, doors).map_err(PlanError::Uncaught)?;
    let mut units = vec![];
    let mut unnamed: Vec<String> = vec![];
    for i in &ids {
        let named = image.as_ref().filter(|_| hosted[i].image);
        let sized = resources.get(i).copied();
        if let Some((_, argv)) = parted.get(i) {
            let (parts, mem) = match listed.get(i) {
                Some(parts) => (
                    parts.clone(),
                    mem_by_part.get(i).cloned().unwrap_or_default(),
                ),
                None if product_of(i).is_some() => read_sized_parts(i, argv, cwd, build_checkout)?,
                None => (read_parts(i, argv, cwd, build_checkout)?, IndexMap::new()),
            };
            for part in parts {
                let sized = part_resources(sized, mem.get(&part).copied());
                let name = format!("{i}:{part}");
                if !is_unit_name(&name) {
                    unnamed.push(name);
                }
                units.push(unit(i, &asks[i], Some(&part), sized, named));
            }
        } else {
            if !is_unit_name(i) {
                unnamed.push(i.clone());
            }
            units.push(unit(i, &asks[i], None, sized, named));
        }
    }
    if !unnamed.is_empty() {
        return Err(Refused(format!(
            "unit(s) bx cannot name (at most {UNIT_NAME_MAX} of A-Z a-z 0-9 _ - . :): {}",
            unnamed.join(", ")
        )));
    }
    Ok(units)
}

#[cfg(test)]
mod tests {
    use super::{
        doors_in, hosted_runs, is_unit_name, lane_asks, leg_parts, leg_slice, network_lane,
        parse_runci, plan, read_parts, read_sized_parts, tree_image, unit, Asks, Hosted,
        LaneTables, NetworkDoor, PlanError, Table, KCONFIG_TOOL, SANDBOX_CAPABILITY, UNIT_NAME_MAX,
    };
    use indexmap::IndexMap;
    use std::path::Path;
    use wz_corpus::py::J;
    use wz_corpus::yaml::safe_load;

    /// Every table of `runci_plan.py` that says what of a lane, found by its name, and the fields of
    /// what a unit asks.
    const PYTHON_TABLES: &str = "import dataclasses, json, re, sys\nsys.path.insert(0, sys.argv[1])\nimport runci_plan\nnamed = re.compile(r'LANE_[A-Z_]+|[A-Z_]+_COMMANDS|[A-Z_]*PARTED(_LANES)?')\nsaid = {n: v for n, v in vars(runci_plan).items() if named.fullmatch(n)}\nsaid['asks'] = [f.name for f in dataclasses.fields(runci_plan.Asks)]\nprint(json.dumps(said))\n";

    const LEDGER: &str = concat!(
        "    _runci_legs_open C9 \"${WZ_C9_PART:-}\" || return 1\n",
        "    _runci_leg a.selftest -- python3 scripts/lib/a.py --selftest\n",
        "    _runci_leg a --after a.selftest -- python3 scripts/lib/a.py --check\n",
        "    _runci_leg b -- \\\n        python3 scripts/lib/b.py\n",
        "    _runci_leg c.selftest -- python3 scripts/lib/c.py --selftest\n",
        "    _runci_leg d -- python3 scripts/lib/d.py\n",
        "    _runci_leg c --after c.selftest,d -- python3 scripts/lib/c.py\n",
        "    _runci_legs_close\n",
    );

    #[test]
    fn runci_plan_a_lane_that_runs_the_kconfig_provisioner_asks_its_venv() {
        let text = "layer_k() {\n    bash scripts/provision-kconfiglib.sh || return 1\n}\nlayer_l() {\n    _runci_leg kconfig -- bash scripts/provision-kconfiglib.sh\n}\nlayer_m() {\n    # scripts/provision-kconfiglib.sh is not run here\n    true\n}\nrun_layer K layer_k || overall=1\nrun_layer L layer_l || overall=1\nrun_layer M layer_m || overall=1\n";
        let one = |what: &str| Table::from([("M".to_string(), vec![what.to_string()])]);
        let packages = LaneTables {
            packages: one("zlib1g-dev"),
            ..LaneTables::default()
        };
        let asks = lane_asks(text, &packages, &[]).expect("the asks");
        // Red if a lane that provisions the Kconfig interpreter is placed on a machine without its
        // tool, or asks the venv package itself, which the tool's entry carries.
        for lane in ["K", "L"] {
            assert_eq!(
                (asks[lane].tools.clone(), asks[lane].packages.clone()),
                (vec![KCONFIG_TOOL.to_string()], vec![])
            );
        }
        // Red if a lane that only names the provisioner in a comment is held to the tool.
        assert_eq!(
            (asks["M"].tools.clone(), asks["M"].packages.clone()),
            (vec![], vec!["zlib1g-dev".to_string()])
        );
        let tools = LaneTables {
            tools: one(KCONFIG_TOOL),
            modules: one("vsock_loopback"),
            ..LaneTables::default()
        };
        let by_table = lane_asks(text, &tools, &[]).expect("the asks");
        // Red if a lane that provisions by another way loses the tool its table row gives it.
        assert_eq!(by_table["M"].tools, vec![KCONFIG_TOOL]);
        let unit = unit("M", &by_table["M"], None, None, None);
        // Red if a unit leaves out the tools it asks: bx would give it a machine without them.
        assert_eq!(unit.get("tools"), Some(&J::strs([KCONFIG_TOOL])));
        // Red if it leaves out the kernel modules: the lane fails on a machine without them.
        assert_eq!(unit.get("modules"), Some(&J::strs(["vsock_loopback"])));
    }

    /// Red if a tree that arms a flag the census no longer has cannot be read (an older commit's
    /// unit, read for a comparison), or reads as one that arms nothing.
    #[test]
    fn runci_plan_an_arming_no_census_row_names_is_its_own_need() {
        let text = "layer_g() {\n    WZ_GONE_PROBE_REQUIRE=1 cargo test -p x\n}\nrun_layer G layer_g || overall=1\n";
        let asks = lane_asks(text, &LaneTables::default(), &[]).expect("the asks");
        assert_eq!(
            asks["G"].needs,
            vec!["WZ_GONE_PROBE_REQUIRE (armed, and no row of armed_oracle_census.py names its oracles)".to_string()]
        );
    }

    /// Red if a unit loses the resources its lane declares, writes them under other names than
    /// bx reads (`parallelism`, `mem_gb`) or out of the Python's order, or writes them for a lane
    /// that declares none; or if a part of a sized lane is planned without them.
    #[test]
    fn runci_plan_a_unit_carries_the_resources_its_lane_declares() {
        let asks = Asks {
            needs: vec!["gh".to_string()],
            ..Asks::default()
        };
        let sized = unit("A", &asks, Some("shard-1-of-3"), Some((8, 4)), None);
        let J::Dict(fields) = &sized else {
            panic!("a unit is a mapping");
        };
        let keys: Vec<&str> = fields.iter().map(|(key, _)| key.as_str()).collect();
        assert_eq!(
            keys,
            [
                "name",
                "argv",
                "exclusive",
                "needs",
                "parallelism",
                "mem_gb"
            ]
        );
        assert_eq!(sized.get("parallelism"), Some(&J::Int(8)));
        assert_eq!(sized.get("mem_gb"), Some(&J::Int(4)));
        let bare = unit("A", &Asks::default(), None, None, None);
        assert_eq!((bare.get("parallelism"), bare.get("mem_gb")), (None, None));
        let text = "layer_a() {\n    local part=\"${WZ_A_PART:-}\"\n}\nlayer_c() {\n    true\n}\nrun_layer A layer_a || overall=1\nrun_layer C layer_c || overall=1\n";
        let hosted: IndexMap<String, Hosted> = ["A", "C"]
            .into_iter()
            .map(|lane| (lane.to_string(), Hosted::default()))
            .collect();
        let tables = LaneTables {
            parted: IndexMap::from([(
                "A".to_string(),
                (
                    "WZ_A_PART".to_string(),
                    vec![
                        "printf".to_string(),
                        "shard-0-of-2\\nshard-1-of-2\\n".to_string(),
                    ],
                ),
            )]),
            resources: IndexMap::from([("A".to_string(), (8, 4))]),
            ..LaneTables::default()
        };
        let units = plan(text, &hosted, &tables, Path::new("."), None, &[]).expect("the plan");
        let sizes: Vec<(String, Option<J>, Option<J>)> = units
            .iter()
            .map(|u| {
                (
                    u.get("name").and_then(J::as_str).unwrap_or("").to_string(),
                    u.get("parallelism").cloned(),
                    u.get("mem_gb").cloned(),
                )
            })
            .collect();
        assert_eq!(
            sizes,
            vec![
                (
                    "A:shard-0-of-2".to_string(),
                    Some(J::Int(8)),
                    Some(J::Int(4))
                ),
                (
                    "A:shard-1-of-2".to_string(),
                    Some(J::Int(8)),
                    Some(J::Int(4))
                ),
                ("C".to_string(), None, None),
            ]
        );
    }

    /// Red if a part whose product says its memory is given the lane's, the part beside it is given
    /// that part's, a part of a lane that declares no resources is given a memory alone, the memory
    /// a lister names is dropped or read as a name, or a second word that is no whole GB is taken.
    #[test]
    fn runci_plan_a_part_asks_the_memory_its_product_says() {
        let text = "layer_a() {\n    local part=\"${WZ_A_PART:-}\"\n}\nrun_layer FM layer_a || overall=1\n";
        let hosted: IndexMap<String, Hosted> =
            IndexMap::from([("FM".to_string(), Hosted::default())]);
        let lister = |printed: &str| vec!["printf".to_string(), "%b".into(), printed.to_string()];
        let said = lister("api-trace\\nroot.M.m-cfg\\t2\\n");
        let listed_here = LaneTables {
            parted: IndexMap::from([("FM".to_string(), ("WZ_A_PART".to_string(), said.clone()))]),
            resources: IndexMap::from([("FM".to_string(), (8, 4))]),
            ..LaneTables::default()
        };
        let listed_before = LaneTables {
            parted: IndexMap::from([(
                "FM".to_string(),
                ("WZ_A_PART".to_string(), vec!["false".to_string()]),
            )]),
            listed: IndexMap::from([(
                "FM".to_string(),
                vec!["api-trace".to_string(), "root.M.m-cfg".to_string()],
            )]),
            mem_by_part: IndexMap::from([(
                "FM".to_string(),
                IndexMap::from([("root.M.m-cfg".to_string(), 2)]),
            )]),
            ..listed_here.clone()
        };
        let undeclared = LaneTables {
            resources: IndexMap::new(),
            ..listed_before.clone()
        };
        let sizes = |tables: &LaneTables| -> Vec<(Option<J>, Option<J>)> {
            plan(text, &hosted, tables, Path::new("."), None, &[])
                .expect("the plan")
                .iter()
                .map(|u| (u.get("parallelism").cloned(), u.get("mem_gb").cloned()))
                .collect()
        };
        let want = vec![
            (Some(J::Int(8)), Some(J::Int(4))),
            (Some(J::Int(8)), Some(J::Int(2))),
        ];
        assert_eq!(sizes(&listed_here), want);
        assert_eq!(sizes(&listed_before), want);
        assert_eq!(sizes(&undeclared), vec![(None, None), (None, None)]);
        assert_eq!(
            read_parts("FM", &said, Path::new("."), None).expect("the names"),
            ["api-trace", "root.M.m-cfg"]
        );
        for word in ["0", "2.5", "x", "-1"] {
            let argv = lister(&format!("p {word}\\n"));
            let got = read_sized_parts("FM", &argv, Path::new("."), None);
            assert!(
                matches!(&got, Err(PlanError::Refused(m)) if m.contains("is no whole GB")),
                "{word}: {got:?}"
            );
        }
    }

    const IMAGE_JOBS: &str = "jobs:\n  cost:\n    needs: image\n    container: ${{ needs.image.outputs.container }}\n    steps:\n      - run: bash scripts/run-ci.sh --layer A\n  other:\n    container: ubuntu:24.04\n    steps:\n      - run: bash scripts/run-ci.sh --layer C\n";

    /// Red if a unit whose hosted job runs in the build image does not name the tree's image, whole
    /// or part, or names it out of the Python's order; if a unit whose job runs in no image or in
    /// another names one; or if a tree whose bx.toml declares no image is read as declaring one.
    #[test]
    fn runci_plan_a_unit_names_the_image_where_its_hosted_job_runs_in_it() {
        let bx = "[platform.linux]\nimage = \"none\"\n\n[image]\nlock = \"scripts/image/image.lock\"\nselect = [\"noble\", \"build\"]\nrepository = \"images/x\"\n";
        let image = tree_image(bx).expect("the table reads");
        assert_eq!(
            image,
            Some(J::Dict(vec![
                ("lock".into(), J::s("scripts/image/image.lock")),
                ("select".into(), J::strs(["noble", "build"])),
                ("repository".into(), J::s("images/x")),
            ]))
        );
        assert_eq!(tree_image("[platform.linux]\nimage = \"none\"\n"), Ok(None));
        assert!(tree_image("[image]\nlock = \"l\"\n").is_err());
        let hosted = hosted_runs(&[safe_load(IMAGE_JOBS).expect("the workflow")])
            .expect("each lane runs in one place");
        assert_eq!((hosted["A"].image, hosted["C"].image), (true, false));
        let text = "layer_a() {\n    local part=\"${WZ_A_PART:-}\"\n}\nlayer_c() {\n    true\n}\nrun_layer A layer_a || overall=1\nrun_layer C layer_c || overall=1\n";
        let tables = LaneTables {
            resources: IndexMap::from([("A".to_string(), (8, 4))]),
            image: image.clone(),
            ..LaneTables::default()
        };
        let images = |tables: &LaneTables| -> Vec<(String, Option<J>)> {
            plan(text, &hosted, tables, Path::new("."), None, &[])
                .expect("the plan")
                .iter()
                .map(|u| {
                    let name = u.get("name").and_then(J::as_str).unwrap_or("");
                    (name.to_string(), u.get("image").cloned())
                })
                .collect()
        };
        assert_eq!(
            images(&tables),
            vec![("A".to_string(), image.clone()), ("C".to_string(), None)]
        );
        let parted = LaneTables {
            parted: IndexMap::from([(
                "A".to_string(),
                ("WZ_A_PART".to_string(), vec!["false".to_string()]),
            )]),
            listed: IndexMap::from([("A".to_string(), vec!["p".to_string()])]),
            ..tables.clone()
        };
        assert_eq!(
            images(&parted),
            vec![("A:p".to_string(), image.clone()), ("C".to_string(), None)]
        );
        let J::Dict(fields) = unit("A", &Asks::default(), None, Some((8, 4)), image.as_ref())
        else {
            panic!("a unit is a mapping");
        };
        let keys: Vec<&str> = fields[3..].iter().map(|(key, _)| key.as_str()).collect();
        assert_eq!(keys, ["parallelism", "mem_gb", "image"]);
        // Red if a lane run in the image is planned for a tree that names no image.
        let refused = plan(
            text,
            &hosted,
            &LaneTables::default(),
            Path::new("."),
            None,
            &[],
        );
        assert!(
            matches!(&refused, Err(PlanError::Refused(m)) if m.contains("declares no [image]") && m.ends_with(": A")),
            "{refused:?}"
        );
    }

    /// Red if a lane one job runs in the build image and another on the runner is planned in either.
    #[test]
    fn runci_plan_a_lane_hosted_in_two_places_is_refused() {
        let again = "  again:\n    steps:\n      - run: bash scripts/run-ci.sh --layer A\n";
        let two = safe_load(&format!("{IMAGE_JOBS}{again}")).expect("the workflow");
        let said = hosted_runs(&[two]).expect_err("two places");
        assert!(
            said.contains("lane A runs in the build image in one hosted job"),
            "{said}"
        );
        let same = again.replace(
            "    steps",
            "    container: ${{ needs.image.outputs.container }}\n    steps",
        );
        let one = safe_load(&format!("{IMAGE_JOBS}{same}")).expect("the workflow");
        assert!(hosted_runs(&[one]).expect("one place")["A"].image);
    }

    /// Red if a lane whose parts a caller read (one parted by a product) has its lister run, or
    /// is planned by other parts than those; or if Layer FM is not parted by its product.
    #[test]
    fn runci_plan_a_lane_listed_by_its_caller_runs_no_lister() {
        let text =
            "layer_a() {\n    local part=\"${WZ_A_PART:-}\"\n}\nrun_layer A layer_a || overall=1\n";
        let hosted: IndexMap<String, Hosted> =
            IndexMap::from([("A".to_string(), Hosted::default())]);
        let tables = LaneTables {
            parted: IndexMap::from([(
                "A".to_string(),
                ("WZ_A_PART".to_string(), vec!["false".to_string()]),
            )]),
            listed: IndexMap::from([(
                "A".to_string(),
                vec!["api-trace".to_string(), "root.M.m.cfg".to_string()],
            )]),
            ..LaneTables::default()
        };
        let units = plan(text, &hosted, &tables, Path::new("."), None, &[]).expect("the plan");
        let names: Vec<&str> = units
            .iter()
            .map(|u| u.get("name").and_then(J::as_str).unwrap_or(""))
            .collect();
        assert_eq!(names, vec!["A:api-trace", "A:root.M.m.cfg"]);
        assert_eq!(super::product_of("FM"), Some("formal-units"));
        assert_eq!(super::product_of("C1bnl"), None);
        assert!(super::INPUT_PARTED.contains(&"FM"));
        assert!(!super::CRATE_PARTED.contains(&"FM") && !super::LEG_TABLE_PARTED.contains(&"FM"));
    }

    #[test]
    fn runci_plan_tables_match_the_python_modules() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../scripts/lib");
        let said = std::process::Command::new("python3")
            .args(["-c", PYTHON_TABLES])
            .arg(&root)
            .output()
            .expect("python3 runs");
        assert!(
            said.status.success(),
            "{}",
            String::from_utf8_lossy(&said.stderr)
        );
        let python: serde_json::Value = serde_json::from_slice(&said.stdout).expect("the tables");
        use std::collections::BTreeMap;
        let rows = |table: &[(&str, &[&str])]| {
            serde_json::json!(super::table(table).into_iter().collect::<BTreeMap<_, _>>())
        };
        let word = vec!["x".to_string()];
        let asks = super::Asks {
            needs: word.clone(),
            packages: word.clone(),
            capabilities: word.clone(),
            tools: word.clone(),
            modules: word,
        };
        let J::Dict(fields) = unit("L", &asks, None, None, None) else {
            panic!("a unit is a mapping");
        };
        let asked: Vec<&String> = fields[3..].iter().map(|(key, _)| key).collect();
        let port = serde_json::json!({
            "JOB_ARMED_COMMANDS": rows(super::JOB_ARMED_COMMANDS),
            "LANE_COMMANDS": rows(super::LANE_COMMANDS),
            "LANE_PACKAGES": rows(super::LANE_PACKAGES),
            "LANE_TOOLS": rows(super::LANE_TOOLS),
            "LANE_MODULES": rows(super::LANE_MODULES),
            "PARTED_LANES": super::parted_lanes().into_iter().collect::<BTreeMap<_, _>>(),
            "LEG_PARTED": super::LEG_PARTED,
            "INPUT_PARTED": super::INPUT_PARTED,
            "CRATE_PARTED": super::CRATE_PARTED,
            "LEG_TABLE_PARTED": super::LEG_TABLE_PARTED,
            "PRODUCT_PARTED": super::PRODUCT_PARTED.iter().copied().collect::<BTreeMap<_, _>>(),
            "VERIFY_PARTED": super::VERIFY_PARTED,
            "asks": asked,
        });
        // Red if a table of the planner is not this port's, or the planner has a table, or a unit
        // a field, this port does not know: the units it makes are not the ones bx is given.
        assert_eq!(port, python);
    }

    #[test]
    fn runci_plan_a_lane_whose_tests_need_a_stack_asks_for_one() {
        let doors = vec![
            NetworkDoor {
                network: "multicast-loopback".into(),
                path: "crates/aa/tests/it/files/pairs.rs".into(),
                test: "a_pair_test".into(),
            },
            NetworkDoor {
                network: "multicast-loopback".into(),
                path: "crates/bb/src/host_group.rs".into(),
                test: "a_group_test".into(),
            },
        ];
        // Red if a lane running a door's test, by its file, a name within it, a library filter or
        // its own name, is not read as running it, or one running another crate's or name's is.
        for (body, runs) in [
            ("    wz_test_args aa pairs\n    cargo test -p aa \"${WZ_TEST_ARGS[@]}\" -- --ignored\n", true),
            ("    wz_test_args aa pairs a_pair\n", true),
            ("    wz_test_args aa pairs another_test\n", false),
            ("    wz_test_args cc pairs\n", false),
            ("    cargo test -p aa -- --exact \"${WZ_TEST_PREFIX}a_pair_test\"\n", true),
            ("    cargo test -p bb --quiet \\\n        --lib host_group:: -- --ignored\n", true),
            ("    cargo test -p bb --lib host_group::tests::a_group -- --ignored\n", true),
            ("    cargo test -p bb --lib multicast:: -- --ignored\n", false),
            ("    cargo test -p aa --lib host_group:: -- --ignored\n", false),
        ] {
            assert_eq!(network_lane(body, &doors), runs, "{body:?}");
        }
        let text = concat!(
            "layer_n() {\n    wz_test_args aa pairs\n}\n",
            "layer_g() {\n    _runci_guarded_test \"G a\" cargo test -p aa\n}\n",
            "layer_k() {\n    bash scripts/kit-lane.sh run\n}\n",
            "layer_p() {\n    python3 scripts/lib/x.py --check\n}\n",
            "run_layer N layer_n || overall=1\nrun_layer G layer_g || overall=1\n",
            "run_layer K layer_k || overall=1\nrun_layer P layer_p || overall=1\n",
        );
        let asks = lane_asks(text, &LaneTables::default(), &doors).expect("the asks");
        // Red if a lane whose tests run in a stack, by a door, a guarded leg or a script that runs
        // one, is placed on a machine that cannot make it, or a lane that runs none is held to one.
        let caps: Vec<Vec<String>> = ["N", "G", "K", "P"]
            .iter()
            .map(|l| asks[*l].capabilities.clone())
            .collect();
        let stack = vec![SANDBOX_CAPABILITY.to_string()];
        assert_eq!(caps, vec![stack.clone(), stack.clone(), stack, vec![]]);
    }

    #[test]
    fn runci_plan_doors_are_read_from_the_code_of_the_test_sources() {
        let mut texts = std::collections::BTreeMap::new();
        texts.insert(
            "crates/aa/src/group.rs".to_string(),
            concat!(
                "fn t() {\n    if enter_network(\n        \"multicast-loopback\",\n",
                "        &wz_codegen_build::libtest_name!(a_group_test),\n        &[],\n    ) {}\n}\n",
                "// enter_network(\"isolated\", &libtest_name!(an_example), &[])\n",
            )
            .to_string(),
        );
        texts.insert(
            "scripts/x.rs".to_string(),
            "enter_network(\"isolated\", &libtest_name!(not_a_crate), &[])".to_string(),
        );
        let doors = doors_in(&texts);
        // Red if a door wrapped over lines is missed, a door in a comment or outside crates/ is
        // read, or a library source's module is not the one its tests are named under.
        assert_eq!(
            doors,
            vec![NetworkDoor {
                network: "multicast-loopback".into(),
                path: "crates/aa/src/group.rs".into(),
                test: "a_group_test".into(),
            }]
        );
        assert_eq!(doors[0].module().as_deref(), Some("group"));
        assert_eq!((doors[0].krate(), doors[0].stem()), ("aa", "group"));
    }

    #[test]
    fn runci_plan_leg_parts_join_the_legs_one_leans_on() {
        let parts = leg_parts(LEDGER);
        let got: Vec<(&str, Vec<&str>)> = parts
            .iter()
            .map(|(k, v)| (k.as_str(), v.iter().map(String::as_str).collect()))
            .collect();
        assert_eq!(
            got,
            vec![
                ("a.selftest", vec!["a.selftest", "a"]),
                ("b", vec!["b"]),
                ("c.selftest", vec!["c.selftest", "d", "c"]),
            ]
        );
        let sliced = leg_slice(LEDGER, "b").expect("part b");
        assert_eq!(
            sliced.split('\n').collect::<Vec<_>>(),
            vec![
                "    _runci_legs_open C9 \"${WZ_C9_PART:-}\" || return 1",
                "    _runci_leg b -- \\",
                "        python3 scripts/lib/b.py",
                "    _runci_legs_close",
                "",
            ]
        );
        assert!(leg_slice(LEDGER, "nope").is_err());
    }

    #[test]
    fn runci_plan_split_leaves_the_dispatch_lines_out_of_the_top() {
        let text = "A=1 # set\nf() {\n  :\n}\nrun_layer F layer_f || overall=1\necho done\n";
        let defs = parse_runci(text).unwrap();
        assert_eq!(defs.funcs.keys().collect::<Vec<_>>(), ["f"]);
        assert_eq!(defs.top, "A=1\n\necho done\n");
    }

    #[test]
    fn a_lister_in_a_copy_is_told_the_checkout_its_gates_build_in() {
        let argv: Vec<String> = [
            "sh",
            "-c",
            "printf 'x%s\\n' \"${WZ_VERIFY_BUILD_CHECKOUT##*/}\"",
        ]
        .map(String::from)
        .to_vec();
        let cwd = std::env::temp_dir();
        let told = read_parts("L", &argv, &cwd, Some(Path::new("/srv/builder"))).unwrap();
        assert_eq!(told, ["xbuilder"]);
        let untold = read_parts("L", &argv, &cwd, None).unwrap();
        assert_eq!(untold, ["x"]);
    }

    #[test]
    fn runci_plan_a_unit_is_named_as_bx_reads_a_name() {
        assert!(is_unit_name("C1bzr:lwip-sys.tcp"));
        assert!(is_unit_name(&"p".repeat(UNIT_NAME_MAX)));
        assert!(!is_unit_name("C1bzr:lwip-sys+tcp"));
        assert!(!is_unit_name(&"p".repeat(UNIT_NAME_MAX + 1)));
        assert!(!is_unit_name(""));
        let argv: Vec<String> = ["sh", "-c", "printf 'p+1\\n'"].map(String::from).to_vec();
        let refused = read_parts("L", &argv, &std::env::temp_dir(), None);
        assert!(
            refused.is_err(),
            "a part bx cannot carry was read: {refused:?}"
        );
    }
}

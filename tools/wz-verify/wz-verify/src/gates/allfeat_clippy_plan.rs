// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! `allfeat-clippy-plan`: the configurations every workspace member is clippied in (Layer
//! C1bf), and which shard runs each.
//!
//! The gate Layer C1bf of `scripts/run-ci.sh` runs, as `scripts/wz-verify.sh
//! allfeat_clippy_plan`. It is the port of the script of the same name, whose output it gave byte
//! for byte; that script is deleted, and the rule is this file's. The sets and their arguments are
//! [`crate::gates::doc_feature_sets::clippy_arguments`]'s. It reads its argv by hand: `plan
//! [--shard I --shards N]`, `--check` and `--selftest`.
//!
//! # The rule
//!
//! Every member of the `crates` workspace is clippied (Layer C1bf) in each of its largest
//! configurations: one build with every feature on, or, for a crate that refuses some combination
//! of its features by `compile_error!`, each set its manifest declares under
//! `[package.metadata.wz-docs]`, read through `doc_feature_sets`; and, where it declares a feature,
//! in its default configuration with every target, one member to a command, so no other member's
//! features are unified into what its own tests build; and, where its library is a `cdylib` or a
//! `staticlib`, as its consumer builds it: the library target alone, which compiles no
//! dev-dependency, so none of their features is unified into it; and in each shape its manifest
//! declares a program outside the workspace builds it in (`[[package.metadata.wz.consumer-shapes]]`),
//! built and linked as that program builds it. Every configuration is clippied with every target
//! unless its set declares `clippy-targets`. The configurations are partitioned
//! into shards by their measured cost (`scripts/lib/allfeat_clippy_costs.txt`); `plan` prints a
//! shard's commands, and `--check` refuses a manifest whose sets leave a feature out, a selector it
//! does not know, or a cost row with no configuration.
//!
//! # Differences from the script
//! 1. A failing selftest check prints its own line on stderr and exits 1, where the script dies
//!    with an `AssertionError` traceback (exit 1); a passing selftest prints the same line.
//! 2. A `cargo metadata` whose output is no JSON, and a cost table that cannot be read, are
//!    one-line refusals (exit 1) where the script dies with a traceback (exit 1).
//! 3. A cost row's seconds are ASCII digits; the script's `str.isdigit` also takes other
//!    scripts' digits, which `int()` then refuses with a traceback.

use wz_corpus::py::{self, J};
use wz_corpus::Corpus;

use crate::gate::{Context, Docstring, Gate, Origin, Reads, Report};
use crate::gates::doc_feature_sets::{
    clippy_arguments, ALL_FEATURES, ALL_TARGETS, METADATA_KEY, NO_DEFAULT_FEATURES,
};

/// What a run reads, which a plan keys the run by (PORTING.md, "Wiring a ported gate", 5).
pub const READS: Reads = Reads {
    graph: true,
    paths: &["scripts/lib/allfeat_clippy_costs.txt"],
    env: &[],
    outside: &[],
};

/// The cost table, read from the tree.
pub const COSTS: &str = "scripts/lib/allfeat_clippy_costs.txt";
/// What a configuration the table does not record weighs.
pub const UNMEASURED_SECONDS: i64 = 60;

/// The script's docstring, printed on a usage error.
pub const USAGE_DOC: Docstring = r#"R4491 (no register item) -- Layer C1bf: the configurations every workspace member is clippied
in, and which shard runs each.

THE POPULATION. Every member of the `crates` workspace, in each of its LARGEST configurations:
one build with every feature on, or, for a crate that refuses some combination of its own
features by `compile_error!`, each set its manifest declares under `[package.metadata.wz-docs]`.
The sets are `doc_feature_sets.py`'s, read through its `cargo_arguments`, so the documentation
lanes and this one hold one statement of what a crate can hold at once, and a crate that grows a
refusal declares it in one place. A manifest whose sets leave a feature in none of them is
refused there and fails this plan, by name.

THE DEFAULT CONFIGURATION. Each member that declares a feature is also clippied as it builds when
no one names a feature (`default`, every target), alone. A test or an example is compiled with its
crate's default features, and a dev-dependency with its own: a crate's tests that import a module
of a dependency behind a feature their default build does not turn on compile in every largest
configuration and in a build of the whole workspace, where another member turns that feature on,
and fail for whoever builds the crate alone. A member that declares no feature builds the same
with every feature on, and is planned once. A set may not be named `default`.

THE PACKAGED LIBRARY. Each member whose library target is a `cdylib` or a `staticlib` (its
manifest's `crate-type`, as cargo metadata lists it) is also clippied as the program that links it
builds it: `-p <member> --lib` with its default features (`library`). A test or bench build
compiles the member's dev-dependencies, and cargo unifies the features those ask of a dependency
into the library's own build, so every other configuration of the member may compile its library
with a dependency's feature on that the consumer's build leaves off. A set may not be named
`library` either.

THE CONSUMER SHAPES. Each shape a member's manifest declares a program outside the workspace
builds it in, `[[package.metadata.wz.consumer-shapes]]` with its `name`, its `features`, whether
with the `default-features` (yes unless it says `false`) and its `profile` (`dev` unless it says),
is built and linked in that shape (`consumer-<name>`): `cargo build -p <member>` with the profile
and features it names, alone. A clippy compiles no link, and the shape a consumer pins is built by
no other configuration: cargo unifies the features of each build of the workspace's packages. A
feature the member does not declare, a key the table does not know and two shapes of one name are
refused. A set may not be named with the `consumer-` prefix.

THE TARGETS. Every configuration is clippied with every target (`--all-targets`), unless its set
declares `clippy-targets`, a list of cargo target selectors, in the same manifest table. That is
for a set whose test targets cannot be built on its configuration: a dev-dependency follows its
own features and not the crate's, so a crate whose selector replaces forms that its
dev-dependencies are written over has tests only on the other set. The manifest says why beside
the declaration. The declaration is `doc_feature_sets.py`'s to read and hold to known selectors,
through its `clippy_arguments`, so this lane, pre-push gate 7, the reduced points and the test
census build the targets one statement names.

WHY EVERY MEMBER. A struct literal, a match or an import names the items of the build its author
made, and a feature that is never on together with another is a composition no lane compiles.
The lane once held a list of the crates that showed one shape of that defect (a `cfg`-gated
`pub` field) and an audit that re-derived the list; the list went red each time a crate grew the
shape, and the other shapes (a type that changes with a feature, an item a feature removes) were
in no list. The population is the workspace now, and there is nothing to keep in step with it.

THE PARTITION. Longest first, onto the shard with the least load so far, ties to the lower
shard: the standard greedy schedule, deterministic, so every shard computes the same partition
and each runs only its own part. The weight of a configuration is the seconds
`allfeat_clippy_costs.txt` records for it; one it does not record weighs `UNMEASURED_SECONDS`,
which is a weight and not a measurement, and with no row at all the partition is a round robin
in the fixed order. The lane prints `C1bf cost: <crate> <label> <seconds>` for each
configuration it ran, which is the table's row form. A row that names a configuration the
workspace no longer has is refused: a weight nobody can spend moves the partition and says
nothing.

Usage:
    wz-verify allfeat_clippy_plan plan [--shard I --shards N]
        one `<crate> <label> <cargo argument>...` line per configuration of shard I, the target
        arguments first
    wz-verify allfeat_clippy_plan --check
        the whole plan's refusals, one line when there are none (Layer C0)
    wz-verify allfeat_clippy_plan --selftest
Exit: 0 printed; 1 usage or the workspace could not be read; 2 a manifest's sets or the cost
table are wrong.
"#;

/// One configuration: its crate, its label and its cargo arguments.
pub type Configuration = (String, String, Vec<String>);

/// `(crate, label) -> seconds`, in the table's order.
pub type Costs = Vec<((String, String), i64)>;

/// The configurations or their weights cannot be decided.
type PlanError = String;

/// What stopped the run before a plan: its report.
type Stop = Report;

fn fail(message: String, code: u8) -> Report {
    let mut report = Report::default();
    report.err(message);
    report.code = code;
    report
}

/// The workspace members of `crates/`, sorted by name.
fn workspace_packages(corpus: &Corpus) -> Result<Vec<J>, Stop> {
    let run = corpus
        .cargo_metadata("", &["--no-deps", "--format-version", "1"])
        .map_err(|e| fail(format!("allfeat-clippy: cargo metadata failed: {e}"), 1))?;
    if run.code != Some(0) {
        return Err(fail(
            format!(
                "allfeat-clippy: cargo metadata failed: {}",
                py::strip(&run.stderr)
            ),
            1,
        ));
    }
    let payload = run
        .json()
        .map_err(|e| fail(format!("allfeat-clippy: cargo metadata failed: {e}"), 1))?;
    let mut packages: Vec<J> = payload
        .get("packages")
        .and_then(serde_json::Value::as_array)
        .into_iter()
        .flatten()
        .map(J::from_serde)
        .collect();
    packages.sort_by(|a, b| {
        let name = |p: &J| {
            p.get("name")
                .and_then(J::as_str)
                .unwrap_or_default()
                .to_string()
        };
        name(a).cmp(&name(b))
    });
    if packages.is_empty() {
        return Err(fail(
            "allfeat-clippy: cargo metadata listed no workspace member".to_string(),
            1,
        ));
    }
    Ok(packages)
}

/// The label of a member's default configuration: the features it builds with when no one
/// names any, with every target.
pub const DEFAULT_LABEL: &str = "default";

/// The label of a packaged library's configuration: its library target alone, default features.
pub const LIBRARY_LABEL: &str = "library";

/// The crate types of a library a program outside the workspace links, built by `-p` alone.
pub const SHIPPED_CRATE_TYPES: &[&str] = &["cdylib", "staticlib"];

/// The prefix of the label of a shape a package's manifest declares a consumer builds it in, which
/// Layer C1bf builds and links where it clippies every other configuration.
pub const CONSUMER_PREFIX: &str = "consumer-";

/// `[(label, cargo build arguments)]` of each shape the package's manifest declares a program
/// outside the workspace builds it in (`[[package.metadata.wz.consumer-shapes]]`): its profile,
/// its default features where it turns them off, then its features. A shape that does not read is
/// refused by what is wrong with it.
pub fn consumer_shapes(package: &J) -> Result<Vec<(String, Vec<String>)>, PlanError> {
    let Some(shapes) = package
        .get("metadata")
        .and_then(|metadata| metadata.get("wz"))
        .and_then(|wz| wz.get("consumer-shapes"))
    else {
        return Ok(Vec::new());
    };
    let J::List(shapes) = shapes else {
        return Err("`consumer-shapes` is no list of tables".to_string());
    };
    let declared = |feature: &str| matches!(package.get("features"), Some(J::Dict(features)) if features.iter().any(|(f, _)| f == feature));
    let mut listed: Vec<(String, Vec<String>)> = Vec::new();
    for shape in shapes {
        let J::Dict(keys) = shape else {
            return Err("a consumer shape is no table".to_string());
        };
        if let Some((key, _)) = keys.iter().find(|(key, _)| {
            !["name", "features", "default-features", "profile"].contains(&key.as_str())
        }) {
            return Err(format!(
                "a consumer shape has the key `{key}`, which no shape reads"
            ));
        }
        let name = shape.get("name").and_then(J::as_str).unwrap_or_default();
        if name.is_empty()
            || !name
                .chars()
                .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-')
        {
            return Err(format!(
                "a consumer shape's name {} is not lower-case letters, digits and `-`",
                py::py_repr_str(name)
            ));
        }
        let label = format!("{CONSUMER_PREFIX}{name}");
        if listed.iter().any(|(seen, _)| *seen == label) {
            return Err(format!("two consumer shapes are named `{name}`"));
        }
        let mut args = match shape.get("profile") {
            None => Vec::new(),
            Some(J::Str(profile)) if profile == "dev" => Vec::new(),
            Some(J::Str(profile)) if profile == "release" => vec!["--release".to_string()],
            Some(J::Str(profile)) if !profile.is_empty() => vec![format!("--profile={profile}")],
            Some(_) => {
                return Err(format!(
                    "the consumer shape `{name}`'s `profile` is no profile name"
                ))
            }
        };
        match shape.get("default-features") {
            None | Some(J::Bool(true)) => {}
            Some(J::Bool(false)) => args.push(NO_DEFAULT_FEATURES.to_string()),
            Some(_) => {
                return Err(format!(
                    "the consumer shape `{name}`'s `default-features` is no boolean"
                ))
            }
        }
        let features: Vec<&str> = match shape.get("features") {
            None => Vec::new(),
            Some(J::List(features)) => features
                .iter()
                .map(J::as_str)
                .collect::<Option<Vec<_>>>()
                .ok_or_else(|| {
                format!("the consumer shape `{name}`'s `features` are not all names")
            })?,
            Some(_) => {
                return Err(format!(
                    "the consumer shape `{name}`'s `features` is no list"
                ))
            }
        };
        if let Some(unknown) = features.iter().find(|feature| !declared(feature)) {
            return Err(format!(
                "the consumer shape `{name}` names the feature `{unknown}`, which the package does not declare"
            ));
        }
        if !features.is_empty() {
            args.push(format!("--features={}", features.join(",")));
        }
        listed.push((label, args));
    }
    Ok(listed)
}

/// Whether a package of cargo metadata has a target of a `SHIPPED_CRATE_TYPES` type.
pub fn ships_a_library(package: &J) -> bool {
    let Some(J::List(targets)) = package.get("targets") else {
        return false;
    };
    targets.iter().any(|target| {
        matches!(target.get("crate_types"), Some(J::List(types))
            if types.iter().any(|t| t.as_str().is_some_and(|t| SHIPPED_CRATE_TYPES.contains(&t))))
    })
}

/// `[(crate, label, cargo arguments)]` for the packages, in the fixed order: each largest
/// configuration of a package, then its default one where it declares a feature (a package
/// that declares none builds the same with every feature on), then its library alone where it
/// ships one, then each shape its manifest declares a consumer builds it in.
pub fn configurations(packages: &[J]) -> Result<Vec<Configuration>, PlanError> {
    let mut listed = Vec::new();
    for package in packages {
        let name = package.get("name").and_then(J::as_str).unwrap_or_default();
        let arguments = clippy_arguments(package).map_err(|error| format!("{name}: {error}"))?;
        for own in [DEFAULT_LABEL, LIBRARY_LABEL] {
            if arguments.iter().any(|(label, _)| label == own) {
                return Err(format!(
                    "{name}: a feature set is named `{own}`, the label of a configuration the plan gives every member"
                ));
            }
        }
        if let Some((label, _)) = arguments
            .iter()
            .find(|(label, _)| label.starts_with(CONSUMER_PREFIX))
        {
            return Err(format!(
                "{name}: a feature set is named `{label}`, with the prefix of a consumer shape"
            ));
        }
        let shapes = consumer_shapes(package).map_err(|error| format!("{name}: {error}"))?;
        listed.extend(
            arguments
                .into_iter()
                .map(|(label, args)| (name.to_string(), label, args)),
        );
        if matches!(package.get("features"), Some(J::Dict(features)) if !features.is_empty()) {
            listed.push((
                name.to_string(),
                DEFAULT_LABEL.to_string(),
                vec![ALL_TARGETS.to_string()],
            ));
        }
        if ships_a_library(package) {
            listed.push((
                name.to_string(),
                LIBRARY_LABEL.to_string(),
                vec!["--lib".to_string()],
            ));
        }
        listed.extend(
            shapes
                .into_iter()
                .map(|(label, args)| (name.to_string(), label, args)),
        );
    }
    Ok(listed)
}

/// `(crate, label) -> seconds` from the table's text: `<crate> <label> <seconds> <source>`.
pub fn parse_costs(text: &str) -> Result<Costs, PlanError> {
    let mut costs: Costs = Vec::new();
    for (number, line) in py::splitlines(text).iter().enumerate() {
        let number = number + 1;
        if py::strip(line).is_empty() || py::lstrip(line).starts_with('#') {
            continue;
        }
        let fields = py::split_ws(line);
        let seconds = fields
            .get(2)
            .filter(|f| f.chars().all(|c| c.is_ascii_digit()))
            .and_then(|f| f.parse::<i64>().ok());
        let (Some(seconds), true) = (seconds, fields.len() >= 4) else {
            return Err(format!(
                "cost table line {number}: want `<crate> <label> <seconds> <source>`: {}",
                py::py_repr_str(line)
            ));
        };
        let key = (fields[0].to_string(), fields[1].to_string());
        if costs.iter().any(|(k, _)| *k == key) {
            return Err(format!(
                "cost table line {number}: {} {} is recorded twice",
                key.0, key.1
            ));
        }
        costs.push((key, seconds));
    }
    Ok(costs)
}

/// The weight of each configuration; a row naming a configuration the workspace lacks is refused.
pub fn weights(listed: &[Configuration], costs: &Costs) -> Result<Vec<i64>, PlanError> {
    let known = |crate_name: &str, label: &str| {
        listed.iter().any(|(c, l, _)| c == crate_name && l == label)
    };
    let mut stale: Vec<&(String, String)> = costs
        .iter()
        .map(|(key, _)| key)
        .filter(|(c, l)| !known(c, l))
        .collect();
    stale.sort();
    if !stale.is_empty() {
        let named: Vec<String> = stale
            .iter()
            .take(8)
            .map(|(c, l)| format!("{c} {l}"))
            .collect();
        return Err(format!(
            "the cost table names {} configuration(s) the workspace does not have: {}",
            stale.len(),
            named.join(", ")
        ));
    }
    Ok(listed
        .iter()
        .map(|(c, l, _)| {
            costs
                .iter()
                .find(|((kc, kl), _)| kc == c && kl == l)
                .map_or(UNMEASURED_SECONDS, |(_, s)| *s)
        })
        .collect())
}

/// The shard of each configuration: longest first onto the least loaded shard, ties to the
/// lower shard.
pub fn partition(weight: &[i64], shards: usize) -> Vec<usize> {
    let mut load = vec![0i64; shards];
    let mut owner = vec![0usize; weight.len()];
    let mut order: Vec<usize> = (0..weight.len()).collect();
    order.sort_by_key(|&i| (-weight[i], i));
    for index in order {
        let target = (0..shards)
            .min_by_key(|&s| (load[s], s))
            .unwrap_or_default();
        owner[index] = target;
        load[target] += weight[index];
    }
    owner
}

/// The configurations of shard `shard` of `shards`.
pub fn plan(
    listed: &[Configuration],
    costs: &Costs,
    shard: i64,
    shards: i64,
) -> Result<Vec<Configuration>, PlanError> {
    if shards < 1 || !(0..shards).contains(&shard) {
        return Err(format!("shard {shard} of {shards} is not a shard"));
    }
    let owner = partition(&weights(listed, costs)?, shards as usize);
    Ok(listed
        .iter()
        .zip(owner)
        .filter(|(_, s)| *s as i64 == shard)
        .map(|(entry, _)| entry.clone())
        .collect())
}

fn read_costs(corpus: &Corpus) -> Result<String, Stop> {
    match corpus.text(COSTS) {
        Ok(Some(text)) => Ok(py::universal_newlines(text)),
        Ok(None) => Err(fail(format!("allfeat-clippy: {COSTS} is missing"), 1)),
        Err(e) => Err(fail(format!("allfeat-clippy: {e}"), 1)),
    }
}

/// `(every configuration, the ones of shard I)` for the tree's manifests and cost table.
fn workspace_plan(
    corpus: &Corpus,
    shard: i64,
    shards: i64,
) -> Result<(Vec<Configuration>, Vec<Configuration>), Stop> {
    let packages = workspace_packages(corpus)?;
    let plan_error = |error: PlanError| fail(format!("allfeat-clippy: {error}"), 2);
    let listed = configurations(&packages).map_err(plan_error)?;
    let costs = parse_costs(&read_costs(corpus)?).map_err(plan_error)?;
    let mine = plan(&listed, &costs, shard, shards).map_err(plan_error)?;
    Ok((listed, mine))
}

fn s(text: &str) -> J {
    J::s(text)
}

fn list(items: &[&str]) -> J {
    J::strs(items.iter().copied())
}

fn dict(items: Vec<(&str, J)>) -> J {
    J::Dict(items.into_iter().map(|(k, v)| (k.to_string(), v)).collect())
}

fn strings(items: &[&str]) -> Vec<String> {
    items.iter().map(|s| s.to_string()).collect()
}

/// A failed check: the line the selftest prints for it.
macro_rules! ensure {
    ($cond:expr, $($what:tt)+) => {
        if !$cond {
            return Err(format!($($what)+));
        }
    };
}

fn labels(listed: &[Configuration]) -> Vec<(&str, &str)> {
    listed
        .iter()
        .map(|(c, l, _)| (c.as_str(), l.as_str()))
        .collect()
}

fn narrowed(targets: J) -> J {
    dict(vec![
        ("name", s("narrowed")),
        (
            "features",
            dict(vec![("heap", list(&[])), ("slot", list(&[]))]),
        ),
        (
            "metadata",
            dict(vec![(
                METADATA_KEY,
                dict(vec![(
                    "feature-sets",
                    J::List(vec![
                        dict(vec![("name", s("heap")), ("except", list(&["slot"]))]),
                        dict(vec![
                            ("name", s("slot")),
                            ("except", list(&["heap"])),
                            ("clippy-targets", targets),
                        ]),
                    ]),
                )]),
            )]),
        ),
    ])
}

/// The selftest's checks; `Err` is the first that failed.
pub fn selftest_checks(costs_text: &str) -> Result<(), String> {
    let plain = dict(vec![
        ("name", s("plain")),
        ("features", dict(vec![("a", list(&[])), ("b", list(&[]))])),
    ]);
    let split_metadata = dict(vec![(
        METADATA_KEY,
        dict(vec![(
            "feature-sets",
            J::List(vec![
                dict(vec![("name", s("ap-only")), ("except", list(&["mcu"]))]),
                dict(vec![("name", s("mcu-only")), ("except", list(&["ap"]))]),
            ]),
        )]),
    )]);
    let split = dict(vec![
        ("name", s("split")),
        (
            "features",
            dict(vec![("ap", list(&[])), ("mcu", list(&[]))]),
        ),
        ("metadata", split_metadata.clone()),
    ]);
    let listed = configurations(&[plain, split])?;
    ensure!(
        labels(&listed)
            == [
                ("plain", "all"),
                ("plain", DEFAULT_LABEL),
                ("split", "ap-only"),
                ("split", "mcu-only"),
                ("split", DEFAULT_LABEL)
            ],
        "the population is not one configuration per set and the default one: {listed:?}"
    );
    ensure!(
        listed[1].2 == [ALL_TARGETS],
        "the default configuration is not every target with the default features: {listed:?}"
    );
    let featureless =
        configurations(&[dict(vec![("name", s("bare")), ("features", dict(vec![]))])])?;
    ensure!(
        labels(&featureless) == [("bare", "all")],
        "a package that declares no feature is planned twice in one build: {featureless:?}"
    );
    let shipped = |name: &str, types: &[&str]| {
        dict(vec![
            ("name", s(name)),
            ("features", dict(vec![])),
            (
                "targets",
                J::List(vec![
                    dict(vec![("name", s(name)), ("crate_types", list(types))]),
                    dict(vec![("name", s("tool")), ("crate_types", list(&["bin"]))]),
                ]),
            ),
        ])
    };
    let libraries = configurations(&[
        shipped("dylib", &["cdylib", "rlib"]),
        shipped("archive", &["staticlib"]),
        shipped("linked", &["rlib"]),
    ])?;
    // Red if a crate-type is read off a target that is not the library, or an rlib is taken for
    // a library a program outside the workspace links.
    ensure!(
        labels(&libraries)
            == [
                ("dylib", "all"),
                ("dylib", LIBRARY_LABEL),
                ("archive", "all"),
                ("archive", LIBRARY_LABEL),
                ("linked", "all")
            ],
        "a packaged library is not clippied alone, or another one is: {libraries:?}"
    );
    ensure!(
        libraries[1].2 == ["--lib"],
        "the packaged library is not its library target with the default features: {libraries:?}"
    );
    let consumer = |shapes: J| {
        dict(vec![
            ("name", s("app")),
            (
                "features",
                dict(vec![("full", list(&[])), ("peer", list(&[]))]),
            ),
            (
                "metadata",
                dict(vec![("wz", dict(vec![("consumer-shapes", shapes)]))]),
            ),
        ])
    };
    let built = configurations(&[consumer(J::List(vec![
        dict(vec![
            ("name", s("analyzer")),
            ("features", list(&["full"])),
            ("profile", s("release")),
        ]),
        dict(vec![
            ("name", s("lean")),
            ("features", list(&["peer"])),
            ("default-features", J::Bool(false)),
        ]),
    ]))])?;
    // Red if a declared shape is not planned, or is planned with another profile or features.
    ensure!(
        labels(&built)
            == [
                ("app", "all"),
                ("app", DEFAULT_LABEL),
                ("app", "consumer-analyzer"),
                ("app", "consumer-lean")
            ],
        "a consumer shape is not planned once: {built:?}"
    );
    ensure!(
        built[2].2 == ["--release", "--features=full"]
            && built[3].2 == [NO_DEFAULT_FEATURES, "--features=peer"],
        "a consumer shape is not its profile and features: {built:?}"
    );
    for (bad, says) in [
        (
            J::List(vec![dict(vec![
                ("name", s("x")),
                ("features", list(&["gone"])),
            ])]),
            "`gone`",
        ),
        (
            J::List(vec![
                dict(vec![("name", s("x"))]),
                dict(vec![("name", s("x"))]),
            ]),
            "two consumer shapes",
        ),
        (
            J::List(vec![dict(vec![("name", s("x")), ("target", s("y"))])]),
            "`target`",
        ),
        (J::List(vec![dict(vec![("name", s("X"))])]), "lower-case"),
        (
            J::List(vec![dict(vec![
                ("name", s("x")),
                ("profile", J::Bool(true)),
            ])]),
            "`profile`",
        ),
        (s("x"), "no list"),
    ] {
        match configurations(&[consumer(bad)]) {
            Err(error) => ensure!(error.contains("app") && error.contains(says), "{error}"),
            Ok(_) => return Err(format!("accepted consumer shapes refused for {says}")),
        }
    }
    let named_set = |label: &str| {
        dict(vec![
            ("name", s("clash")),
            (
                "features",
                dict(vec![("ap", list(&[])), ("mcu", list(&[]))]),
            ),
            (
                "metadata",
                dict(vec![(
                    METADATA_KEY,
                    dict(vec![(
                        "feature-sets",
                        J::List(vec![
                            dict(vec![("name", s(label)), ("except", list(&["mcu"]))]),
                            dict(vec![("name", s("mcu-only")), ("except", list(&["ap"]))]),
                        ]),
                    )]),
                )]),
            ),
        ])
    };
    for own in [DEFAULT_LABEL, LIBRARY_LABEL, "consumer-x"] {
        match configurations(&[named_set(own)]) {
            Err(error) => ensure!(error.contains("clash") && error.contains(own), "{error}"),
            Ok(_) => {
                return Err(format!(
                    "a set named as the {own} configuration was planned"
                ))
            }
        }
    }
    ensure!(
        listed[0].2 == [ALL_TARGETS, ALL_FEATURES],
        "a crate with no sets is not every feature: {listed:?}"
    );
    ensure!(
        listed[2].2 == [ALL_TARGETS, NO_DEFAULT_FEATURES, "--features=ap"],
        "a set's arguments are not its features: {listed:?}"
    );

    let lib_only = configurations(&[narrowed(list(&["--lib"]))])?;
    let shapes: Vec<(&str, &[String])> = lib_only
        .iter()
        .map(|(_, l, a)| (l.as_str(), a.as_slice()))
        .collect();
    let heap = strings(&[ALL_TARGETS, NO_DEFAULT_FEATURES, "--features=heap"]);
    let slot = strings(&["--lib", NO_DEFAULT_FEATURES, "--features=slot"]);
    ensure!(
        shapes[..2] == [("heap", heap.as_slice()), ("slot", slot.as_slice())],
        "only the narrowed set is narrowed: {lib_only:?}"
    );
    let two = configurations(&[narrowed(list(&["--lib", "--bins"]))])?;
    ensure!(
        two[1].2[..2] == ["--lib", "--bins"],
        "two selectors are not both kept: {two:?}"
    );
    for bad in [
        list(&[]),
        list(&["--lob"]),
        list(&["--lib", "--lib"]),
        list(&[ALL_TARGETS, "--lib"]),
        s("--lib"),
    ] {
        let shown = py::py_repr(&bad);
        match configurations(&[narrowed(bad)]) {
            Err(error) => ensure!(
                error.contains("narrowed") && error.contains("slot"),
                "{error}"
            ),
            Ok(_) => return Err(format!("accepted clippy-targets {shown}")),
        }
    }
    let holed = dict(vec![
        ("name", s("holed")),
        (
            "features",
            dict(vec![
                ("ap", list(&[])),
                ("mcu", list(&[])),
                ("both", list(&["ap", "mcu"])),
            ]),
        ),
        ("metadata", split_metadata),
    ]);
    match configurations(&[holed]) {
        Err(error) => ensure!(error.contains("holed") && error.contains("both"), "{error}"),
        Ok(_) => return Err("a manifest with a feature in no set was planned".to_string()),
    }

    let costs = parse_costs("# c l s source\n\nsplit ap-only 300 hosted run 1\n")?;
    ensure!(
        costs == [(("split".to_string(), "ap-only".to_string()), 300)],
        "the table did not read: {costs:?}"
    );
    for bad in [
        "split ap-only 300\n",
        "split ap-only many seconds\n",
        "split ap-only 1 a\nsplit ap-only 2 b\n",
    ] {
        ensure!(
            parse_costs(bad).is_err(),
            "accepted the table {}",
            py::py_repr_str(bad)
        );
    }

    ensure!(
        weights(&listed, &costs)?
            == [
                UNMEASURED_SECONDS,
                UNMEASURED_SECONDS,
                300,
                UNMEASURED_SECONDS,
                UNMEASURED_SECONDS
            ],
        "the weights are not the table's"
    );
    let gone: Costs = vec![(("gone".to_string(), "all".to_string()), 5)];
    match weights(&listed, &gone) {
        Err(error) => ensure!(error.contains("gone all"), "{error}"),
        Ok(_) => return Err("a stale cost row was accepted".to_string()),
    }

    ensure!(
        partition(&[10, 100, 10, 10, 10], 2) == [1, 0, 1, 1, 1],
        "the heavy configuration is not alone"
    );
    ensure!(
        partition(&[5, 5, 5, 5, 5], 2) == [0, 1, 0, 1, 0],
        "equal weights are not a round robin"
    );
    ensure!(
        partition(&[7], 3) == [0],
        "one configuration is not on shard 0"
    );

    let wide: Vec<Configuration> = (0..11)
        .map(|i| (format!("c{i}"), "all".to_string(), Vec::new()))
        .collect();
    let wide_costs: Costs = vec![
        (("c3".to_string(), "all".to_string()), 400),
        (("c7".to_string(), "all".to_string()), 200),
    ];
    let mut seen: Vec<String> = Vec::new();
    for shard in 0..4 {
        seen.extend(
            plan(&wide, &wide_costs, shard, 4)?
                .into_iter()
                .map(|(c, _, _)| c),
        );
    }
    let mut sorted_seen = seen.clone();
    sorted_seen.sort();
    let mut every: Vec<String> = wide.iter().map(|(c, _, _)| c.clone()).collect();
    every.sort();
    ensure!(
        sorted_seen == every,
        "the shards are not the population: {seen:?}"
    );
    sorted_seen.dedup();
    ensure!(
        sorted_seen.len() == seen.len(),
        "a configuration is in two shards: {seen:?}"
    );
    let first: Vec<String> = plan(&wide, &wide_costs, 0, 4)?
        .into_iter()
        .map(|(c, _, _)| c)
        .collect();
    ensure!(
        first == ["c3"],
        "the heaviest is not alone on shard 0: {first:?}"
    );
    for (shard, shards) in [(4, 4), (-1, 4), (0, 0)] {
        ensure!(
            plan(&wide, &wide_costs, shard, shards).is_err(),
            "planned shard {shard} of {shards}"
        );
    }

    parse_costs(costs_text)?;
    Ok(())
}

/// The script's `--selftest`.
pub fn selftest(corpus: &Corpus) -> Report {
    let text = match read_costs(corpus) {
        Ok(text) => text,
        Err(stop) => return stop,
    };
    match selftest_checks(&text) {
        Ok(()) => {
            let mut report = Report::default();
            report.out("allfeat-clippy-plan selftest: OK");
            report
        }
        Err(line) => fail(format!("allfeat-clippy-plan selftest: FAIL -- {line}"), 1),
    }
}

/// `int(value)`: an optional sign and digits, with single underscores between them, and
/// whitespace around.
fn py_int(value: &str) -> Option<i64> {
    let text = py::strip(value);
    let (sign, digits) = match text.strip_prefix('-') {
        Some(rest) => (-1, rest),
        None => (1, text.strip_prefix('+').unwrap_or(text)),
    };
    let ok = !digits.is_empty()
        && !digits.starts_with('_')
        && !digits.ends_with('_')
        && !digits.contains("__")
        && digits.chars().all(|c| c.is_ascii_digit() || c == '_');
    if !ok {
        return None;
    }
    digits
        .replace('_', "")
        .parse::<i64>()
        .ok()
        .map(|n| sign * n)
}

fn usage() -> Report {
    fail(USAGE_DOC.to_string(), 1)
}

/// The gate.
pub struct AllfeatClippyPlan;

/// The gate, as the registry finds it.
pub const GATE: &dyn Gate = &AllfeatClippyPlan;

impl AllfeatClippyPlan {
    fn with_corpus(cx: &Context, then: impl FnOnce(&Corpus) -> Report) -> Report {
        match cx.corpus() {
            Ok(corpus) => then(corpus),
            Err(e) => fail(format!("allfeat-clippy: {e}"), 1),
        }
    }
}

impl Gate for AllfeatClippyPlan {
    fn origin(&self) -> Origin {
        Origin::Retired("wz-verify allfeat_clippy_plan")
    }

    fn wired(&self) -> bool {
        true
    }

    fn reads(&self) -> Option<Reads> {
        Some(READS)
    }

    /// The plan the all-features clippy lane deals, whole and as one shard.
    #[cfg(test)]
    fn lane_forms(&self) -> &'static [&'static [&'static str]] {
        &[&["plan"], &["plan", "--shard", "1", "--shards", "2"]]
    }

    fn check(&self, cx: &Context) -> Report {
        Self::with_corpus(cx, |corpus| match workspace_plan(corpus, 0, 1) {
            Ok((listed, _)) => {
                let mut report = Report::default();
                report.out(format!(
                    "allfeat-clippy: OK -- {} configuration(s) planned",
                    listed.len()
                ));
                report
            }
            Err(stop) => stop,
        })
    }

    fn selftest(&self, cx: &Context) -> Report {
        Self::with_corpus(cx, selftest)
    }

    fn main(&self, cx: &Context, argv: &[String]) -> Report {
        if argv == ["--selftest"] {
            return self.selftest(cx);
        }
        if argv == ["--check"] {
            return self.check(cx);
        }
        if argv.first().map(String::as_str) != Some("plan") {
            return usage();
        }
        let (mut shard, mut shards) = (0, 1);
        let mut rest = &argv[1..];
        while !rest.is_empty() {
            let [flag, value, tail @ ..] = rest else {
                return usage();
            };
            let Some(number) = py_int(value) else {
                return usage();
            };
            match flag.as_str() {
                "--shard" => shard = number,
                "--shards" => shards = number,
                _ => return usage(),
            }
            rest = tail;
        }
        Self::with_corpus(cx, |corpus| match workspace_plan(corpus, shard, shards) {
            Ok((listed, mine)) => {
                let mut report = Report::default();
                report.err(format!(
                    "allfeat-clippy: shard {shard} of {shards}: {} of {} configuration(s)",
                    mine.len(),
                    listed.len()
                ));
                for (crate_name, label, arguments) in &mine {
                    let mut words = vec![crate_name.as_str(), label.as_str()];
                    words.extend(arguments.iter().map(String::as_str));
                    report.out(words.join(" "));
                }
                report
            }
            Err(stop) => stop,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_gate_is_wired_so_parity_has_no_script_to_compare() {
        assert!(super::GATE.wired());
        assert_eq!(super::GATE.name(), "allfeat_clippy_plan");
    }

    #[test]
    fn allfeat_clippy_plan_selftest_checks_pass() {
        assert_eq!(selftest_checks("c all 5 measured\n"), Ok(()));
    }

    #[test]
    fn allfeat_clippy_plan_refuses_a_short_cost_row_with_its_repr() {
        assert_eq!(
            parse_costs("# x\nsplit ap-only 300\n"),
            Err(
                "cost table line 2: want `<crate> <label> <seconds> <source>`: 'split ap-only 300'"
                    .to_string()
            )
        );
    }

    #[test]
    fn allfeat_clippy_plan_reads_shard_numbers_as_python_int_does() {
        assert_eq!(py_int(" 3 "), Some(3));
        assert_eq!(py_int("+1_0"), Some(10));
        assert_eq!(py_int("-1"), Some(-1));
        assert_eq!(py_int("1__0"), None);
        assert_eq!(py_int("x"), None);
    }

    #[test]
    fn allfeat_clippy_plan_partitions_longest_first_onto_the_lightest_shard() {
        assert_eq!(partition(&[1, 9, 5, 5], 2), [0, 0, 1, 1]);
        let listed: Vec<Configuration> = vec![
            (
                "a".to_string(),
                "all".to_string(),
                vec!["--all-features".to_string()],
            ),
            ("b".to_string(), "all".to_string(), vec![]),
        ];
        let costs: Costs = vec![(("b".to_string(), "all".to_string()), 100)];
        assert_eq!(plan(&listed, &costs, 1, 2).map(|p| p.len()), Ok(1));
        assert_eq!(
            plan(&listed, &costs, 2, 2),
            Err("shard 2 of 2 is not a shard".to_string())
        );
    }
}

// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! `wz-verify counts <tree>...`: what each gate that holds a count counts in each tree named
//! ([`Gate::counts`]), as one JSON object: the tree as it was named, the gate, the count, and for
//! each count `held`, what holds it with how many each holds, `repair`, what a change does in
//! place of raising it, `summed`, whether its holders are held to main's by their sum alone, and
//! `answers`, why a holder is owed by nobody ([`Tally`](crate::gate::Tally)).
//!
//! A count is kept by the content of what its gate reads for it ([`Gate::count_reads`]) and by the
//! sources of the gate (`code.rs`), so main's tip, which was a landing's tree before, is not counted
//! again, a landing is counted by the gates whose files it moved, and one that changes a gate is
//! counted anew by that gate. The standard error names each count made anew, and says what the
//! run took.
//!
//! It judges nothing. `scripts/lib/held_counts.py` asks it of the tree a landing puts on main and of
//! main's tip in one run, so both are counted by the rules of one build, and compares them. A tree a
//! gate cannot count fails the run with nothing printed: a count left out would read as one that fell.

use std::collections::BTreeMap;
use std::path::Path;
use std::sync::Arc;
use std::time::{Duration, Instant};

use serde::de::DeserializeOwned;
use serde::Serialize;
use serde_json::{json, Map, Value};
use wz_corpus::jobs::par_map;
use wz_corpus::readings::Readings;
use wz_corpus::records::Records;
use wz_corpus::{pyre, Corpus, ObjectId, SourceFile, Tracer};

use crate::change::read;
use crate::gate::{Gate, Report};
use crate::kept::{Code, Listing};

/// The counts' own directory in the planner's store, and that of what each file gave to one.
const NAME: &str = "gate-counts";
const FILES: &str = "gate-count-files";

/// Where the counts are kept, and by which sources a gate's are named.
pub struct Kept {
    records: Records,
    files: OfFiles,
    readings: Arc<Readings>,
}

/// Where what each file gives a gate is kept, and by which sources a gate's is named.
pub struct OfFiles {
    records: Records,
    code: Code,
}

impl OfFiles {
    /// The machine's, named by `code`.
    pub fn of_this_machine(code: Code) -> Option<OfFiles> {
        let records = Records::of_this_machine(FILES)?;
        Some(OfFiles { records, code })
    }

    /// Those kept in `dir`, every gate of the sources `s1`.
    #[cfg(test)]
    pub fn at(dir: std::path::PathBuf) -> OfFiles {
        OfFiles {
            records: Records::at(dir),
            code: |_| Some("s1"),
        }
    }

    /// Where `gate` keeps its own.
    pub fn parts(&self, gate: &'static str) -> Parts<'_> {
        Parts {
            kept: Some((self, gate)),
        }
    }
}

impl Kept {
    /// The machine's, named by `code`, with what the grammar reads of a file told by `readings`.
    pub fn of_this_machine(code: Code, readings: Arc<Readings>) -> Option<Kept> {
        Some(Kept {
            records: Records::of_this_machine(NAME)?,
            files: OfFiles::of_this_machine(code)?,
            readings,
        })
    }

    /// The name of everything that decides what `gate` counts in the tree `listing` lists.
    fn key(&self, gate: &dyn Gate, listing: &Listing) -> Option<String> {
        let content = listing.content(&gate.count_reads()?)?;
        let said = format!(
            "gate-counts 1\n{}\n{}\n{content}",
            (self.files.code)(gate.name())?,
            gate.name()
        );
        Some(ObjectId::of_blob(said.as_bytes()).to_string())
    }

    fn told(&self, key: &str) -> Option<Value> {
        serde_json::from_str(&self.records.read(key)?).ok()
    }
}

/// Where a gate that reads the whole tree keeps what each file gave it, so a landing reads the
/// files it moved and no other. The files are dealt by their paths into [`Parts::SETS`] sets, one record
/// each: the store keeps fewer records than a tree has files.
#[derive(Clone, Copy, Default)]
pub struct Parts<'k> {
    kept: Option<(&'k OfFiles, &'static str)>,
}

impl<'k> Parts<'k> {
    const SETS: usize = 256;

    /// Keeps nothing.
    pub fn none() -> Parts<'k> {
        Parts { kept: None }
    }

    /// What `of` makes of each file of `paths` the tree holds, by its path and its bytes alone; a
    /// file it makes nothing of is not there. In no order a caller may read.
    pub fn of_files<T: Serialize + DeserializeOwned + Send>(
        &self,
        tree: &Corpus,
        paths: &[String],
        of: impl Fn(&SourceFile) -> Option<T> + Sync,
    ) -> Vec<(String, T)> {
        let asked: Vec<(String, ())> = paths.iter().map(|path| (path.clone(), ())).collect();
        self.of_asked(tree, &asked, |file, ()| of(file))
    }

    /// The same, of each file by what is asked of it too: `of` is handed the question the name of
    /// what it makes holds, so what it reads beside the file belongs in there.
    pub fn of_asked<Q: Serialize + Sync, T: Serialize + DeserializeOwned + Send>(
        &self,
        tree: &Corpus,
        asked: &[(String, Q)],
        of: impl Fn(&SourceFile, &Q) -> Option<T> + Sync,
    ) -> Vec<(String, T)> {
        let files: Vec<(String, (&SourceFile, &Q))> = asked
            .iter()
            .filter_map(|(path, question)| Some((path.clone(), (tree.file(path)?, question))))
            .collect();
        let said = |(file, question): &(&SourceFile, &Q)| {
            let question = serde_json::to_string(question).ok()?;
            Some(format!("{} {question}", file.blob_id().ok()?))
        };
        self.of_each(&files, said, |_, (file, question)| {
            file.bytes().ok()?;
            of(file, question)
        })
    }

    /// What `of` makes of each of `asked`, by its path and by what `said` says of it: all `of` reads.
    /// A set one of which `said` says nothing of is made and not kept.
    pub fn of_each<I: Sync, T: Serialize + DeserializeOwned + Send>(
        &self,
        asked: &[(String, I)],
        said: impl Fn(&I) -> Option<String>,
        of: impl Fn(&str, &I) -> Option<T> + Sync,
    ) -> Vec<(String, T)> {
        let mut sets: Vec<Vec<&(String, I)>> = Vec::new();
        sets.resize_with(Self::SETS, Vec::new);
        for one in asked {
            let name = ObjectId::of_blob(one.0.as_bytes()).to_string();
            let set = usize::from_str_radix(&name[..2], 16).expect("two hexadecimal digits");
            sets[set].push(one);
        }
        let mut out = Vec::new();
        let mut anew = Vec::new();
        for set in sets {
            let key = self.key(&set, &said);
            let told: Option<BTreeMap<String, T>> = key
                .as_ref()
                .and_then(|(kept, key)| serde_json::from_str(&kept.records.read(key)?).ok());
            match told {
                Some(told) => out.extend(told),
                None => anew.push((set, key)),
            }
        }
        let each: Vec<&(String, I)> = anew.iter().flat_map(|(set, _)| set).copied().collect();
        let made = par_map(&each, |(path, one)| pyre::reading(path, || of(path, one)));
        let mut made = each.iter().map(|(path, _)| path).zip(made);
        for (set, key) in anew {
            let of_set: BTreeMap<&String, T> = made
                .by_ref()
                .take(set.len())
                .filter_map(|(path, of)| Some((path, of?)))
                .collect();
            if let Some((kept, key)) = key {
                if let Ok(held) = serde_json::to_string(&of_set) {
                    kept.records.write(&key, &held);
                }
            }
            out.extend(of_set.into_iter().map(|(path, of)| (path.clone(), of)));
        }
        out
    }

    /// The name of what decides what `set` gives, where it is to be kept.
    fn key<I>(
        &self,
        set: &[&(String, I)],
        said: impl Fn(&I) -> Option<String>,
    ) -> Option<(&OfFiles, String)> {
        let (kept, gate) = self.kept?;
        let mut whole = format!("{FILES} 3\n{}\n{gate}\n", (kept.code)(gate)?);
        for (path, one) in set {
            whole.push_str(&format!("{path}\n{}\n", said(one)?));
        }
        Some((kept, ObjectId::of_blob(whole.as_bytes()).to_string()))
    }
}

/// What the parts of a run took.
#[derive(Default)]
struct Took {
    reading: Duration,
    naming: Duration,
    counting: Duration,
    anew: usize,
    asked: usize,
}

/// What `gate` counts in `tree`, which the call names `id`: None for a gate that holds no count, and
/// a failure in `report`. Kept in `kept`, by what it lists the tree to hold, where the count read the
/// tree alone.
fn counted(
    gate: &dyn Gate,
    id: &str,
    tree: &Corpus,
    tracer: &Tracer,
    kept: Option<&(&Kept, Listing)>,
    report: &mut Report,
    took: &mut Took,
) -> Option<Value> {
    let name = gate.name();
    let asked = Instant::now();
    let key = kept.and_then(|(kept, listing)| Some((*kept, kept.key(gate, listing)?)));
    let told = key.as_ref().and_then(|(kept, key)| kept.told(key));
    took.naming += asked.elapsed();
    if told.is_some() {
        took.asked += 1;
        return told;
    }
    let began = Instant::now();
    tracer.begin();
    let parts = kept.map_or_else(Parts::none, |(kept, _)| kept.files.parts(name));
    let counted = gate.counts(tree, &parts);
    let reads = tracer.end();
    let tallies = counted?;
    let mut whole = true;
    for read in &reads {
        if gate
            .count_reads()
            .is_some_and(|declared| !declared.covers(read))
        {
            report.err(format!("gate {name} read {read} outside its READS"));
            report.code = 1;
        }
        whole &= read.place().is_some();
    }
    let tallies = match tallies {
        Ok(tallies) => tallies,
        Err(why) => {
            report.err(format!("counts: {name}: FAIL -- cannot count {id}: {why}"));
            report.code = 1;
            return None;
        }
    };
    let of_gate: Map<String, Value> = tallies
        .into_iter()
        .map(|(count, tally)| {
            let of = json!({"held": tally.held, "repair": tally.repair, "summed": tally.summed, "answers": tally.answers});
            (count, of)
        })
        .collect();
    let of_gate = Value::Object(of_gate);
    took.asked += 1;
    took.anew += 1;
    took.counting += began.elapsed();
    if report.code == 0 {
        report.err(format!(
            "counts: {name}: counted {id} anew, {:.1} s",
            began.elapsed().as_secs_f32()
        ));
        if let Some((kept, key)) = key.filter(|_| whole) {
            kept.records.write(&key, &of_gate.to_string());
        }
    }
    Some(of_gate)
}

/// The counts of `gates` in each tree `args` names, those of `kept` told again.
pub fn command(
    root: &Path,
    gates: &[&'static dyn Gate],
    args: &[String],
    kept: Option<Kept>,
) -> Report {
    let mut report = Report::default();
    if args.is_empty() {
        report.err("wz-verify counts: error: name the trees to count");
        report.code = 2;
        return report;
    }
    let (began, mut took) = (Instant::now(), Took::default());
    let mut trees = Map::new();
    for id in args {
        let tracer = Tracer::default();
        let asked = Instant::now();
        let tree = match read(root, id, &tracer) {
            Ok(tree) => tree,
            Err(why) => return Report::refused(format!("counts: FAIL -- {why}")),
        };
        took.reading += asked.elapsed();
        let asked = Instant::now();
        let tree = tree.reading(kept.as_ref().map(|kept| Arc::clone(&kept.readings)));
        let kept = kept.as_ref().map(|kept| (kept, Listing::of(&tree)));
        took.naming += asked.elapsed();
        let of_tree: Map<String, Value> = gates
            .iter()
            .filter_map(|gate| {
                let kept = kept.as_ref();
                let of = counted(*gate, id, &tree, &tracer, kept, &mut report, &mut took)?;
                Some((gate.name().to_string(), of))
            })
            .collect();
        trees.insert(id.clone(), Value::Object(of_tree));
    }
    if let Some(kept) = &kept {
        kept.readings.keep();
    }
    if report.code == 0 {
        report.out(Value::Object(trees).to_string());
        report.err(format!(
            "counts: {} tree(s) read in {:.1} s, what each count reads named in {:.1} s, {} of {} count(s) \
             made in {:.1} s, all {:.1} s",
            args.len(),
            took.reading.as_secs_f32(),
            took.naming.as_secs_f32(),
            took.anew,
            took.asked,
            took.counting.as_secs_f32(),
            began.elapsed().as_secs_f32()
        ));
    }
    report
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::{AtomicUsize, Ordering};

    use super::*;
    use crate::gate::{Context, Origin, Reads, Tallies, Tally};
    use wz_corpus::scratch::{Fixture, TempDir};

    /// Counts the lines of the one file it reads, and a file more than it declares where that one
    /// says so.
    struct Lines;

    impl Gate for Lines {
        fn origin(&self) -> Origin {
            Origin::Retired("wz-verify lines_gate")
        }

        fn reads(&self) -> Option<Reads> {
            Some(Reads {
                graph: false,
                paths: &["lines.txt"],
                env: &[],
                outside: &["the clock"],
            })
        }

        fn check(&self, _cx: &Context) -> Report {
            Report::default()
        }

        fn selftest(&self, _cx: &Context) -> Report {
            Report::default()
        }

        fn counts(&self, tree: &Corpus, _parts: &Parts) -> Option<Result<Tallies, String>> {
            let text = match tree.text("lines.txt") {
                Ok(Some(text)) => text,
                _ => return Some(Err("no lines.txt".to_string())),
            };
            if text.starts_with("more") {
                let _ = tree.text("other.txt");
            }
            if text.starts_with("now") {
                tree.tracer().now();
            }
            let tally = Tally {
                held: BTreeMap::from([("lines.txt".to_string(), text.lines().count())]),
                repair: "write fewer".to_string(),
                summed: true,
                answers: BTreeMap::from([("lines.txt".to_string(), "read".to_string())]),
            };
            Some(Ok(BTreeMap::from([("lines".to_string(), tally)])))
        }
    }

    fn counted(fx: &Fixture, trees: &[&str]) -> Report {
        kept(fx, trees, None)
    }

    /// The same, by a gate of the sources and with the records in the directory given.
    fn kept(fx: &Fixture, trees: &[&str], by: Option<(&str, &Path)>) -> Report {
        let args: Vec<String> = trees.iter().map(|tree| tree.to_string()).collect();
        let kept = by.map(|(sources, dir)| kept_in(sources, dir));
        command(fx.root(), &[&Lines], &args, kept)
    }

    fn kept_in(sources: &str, dir: &Path) -> Kept {
        Kept {
            records: Records::at(dir.join("counts")),
            files: OfFiles {
                records: Records::at(dir.join("files")),
                code: match sources {
                    "s1" => |_| Some("s1"),
                    _ => |_| Some("s2"),
                },
            },
            readings: Arc::new(Readings::new(Records::at(dir.join("readings")), sources)),
        }
    }

    #[test]
    fn what_a_file_gives_a_count_is_told_again_while_it_stands() {
        let dir = TempDir::new("wz-counts-").unwrap();
        let kept = kept_in("s1", &dir.path);
        let names: Vec<String> = (0..600).map(|n| format!("d/{n}.txt")).collect();
        let long = |moved: &[(&str, &str)], parts: &Parts| {
            let files = names.iter().map(|name| (name.as_str(), "one"));
            let files: BTreeMap<&str, &str> = files.chain(moved.iter().copied()).collect();
            let tree = Corpus::in_memory(files);
            let mut paths = names.clone();
            paths.extend(["empty.txt", "gone.txt"].map(String::from));
            let read = AtomicUsize::new(0);
            let of = parts.of_files(&tree, &paths, |file| {
                read.fetch_add(1, Ordering::SeqCst);
                Some(file.bytes().unwrap().len()).filter(|long| *long > 0)
            });
            let of: BTreeMap<String, usize> = of.into_iter().collect();
            (read.into_inner(), of)
        };
        let parts = |gate| kept.files.parts(gate);
        let empty = ("empty.txt", "");
        let whole = long(&[empty], &Parts::none());
        assert_eq!((whole.0, whole.1.len()), (601, 600));
        assert_eq!(long(&[empty], &parts("g")), whole);
        // Red when a file is read again whose set stands, or one that gave nothing is not told so.
        assert_eq!(long(&[empty], &parts("g")), (0, whole.1.clone()));
        // Red when a file that moved is told as it was, or it makes the whole tree be read again.
        let (read, of) = long(&[empty, ("d/7.txt", "seven")], &parts("g"));
        assert!(
            (1..60).contains(&read),
            "{read} file(s) read for one that moved"
        );
        assert_eq!((of["d/7.txt"], of["d/8.txt"], of.len()), (5, 3, 600));
        // Red when one gate is told what the files gave another.
        assert_eq!(long(&[empty], &parts("h")).0, 601);
        let tracer = Tracer::default();
        let records = tracer.outside("the test's own records");
        for record in records.read_dir(dir.path.join("files")).unwrap() {
            std::fs::write(record.unwrap().path(), "{\"d/7.txt\": \"seven\"}").unwrap();
        }
        // Red when a record that does not read is told as files that gave nothing.
        assert_eq!(long(&[empty], &parts("g")), whole);
    }

    #[test]
    fn what_a_file_gives_is_told_by_what_was_asked_of_it_too() {
        let dir = TempDir::new("wz-counts-").unwrap();
        let kept = kept_in("s1", &dir.path);
        let tree = Corpus::in_memory([("a.txt", "one")]);
        let times = |by: usize| {
            let read = AtomicUsize::new(0);
            let asked = [("a.txt".to_string(), by), ("gone.txt".to_string(), by)];
            let made = kept.files.parts("g").of_asked(&tree, &asked, |file, by| {
                read.fetch_add(1, Ordering::SeqCst);
                Some(file.bytes().unwrap().len() * by)
            });
            (made, read.into_inner())
        };
        let of = |long: usize| vec![("a.txt".to_string(), long)];
        assert_eq!(times(2), (of(6), 1));
        assert_eq!(times(2), (of(6), 0));
        // Red when the question is no part of what the file gave is kept by.
        assert_eq!(times(3), (of(9), 1));
        assert_eq!(times(2), (of(6), 0));
    }

    #[test]
    fn a_count_is_told_again_while_nothing_it_reads_moves() {
        let (fx, dir) = (Fixture::new(), TempDir::new("wz-counts-").unwrap());
        let one = fx.commit(&[("lines.txt", Some("a\n"))], &[]);
        let beside = fx.commit(&[("other.txt", Some("b\n"))], &[]);
        let two = fx.commit(&[("lines.txt", Some("a\nb\n"))], &[]);
        let anew = |trees: &[&str], sources: &str| {
            let report = kept(&fx, trees, Some((sources, &dir.path)));
            assert_eq!(report.code, 0, "{}", report.stderr);
            let told: Value = serde_json::from_str(&report.stdout).expect("one JSON object");
            let held = told[trees[0]]["lines_gate"]["lines"]["held"]["lines.txt"].as_u64();
            (report.stderr.matches(" anew, ").count(), held)
        };
        // Red when a tree is counted that holds what a tree before it held, in one call or two.
        assert_eq!(anew(&[&one, &beside], "s1"), (1, Some(1)));
        assert_eq!(anew(&[&beside], "s1"), (0, Some(1)));
        // Red when the file it reads, or the sources of the gate, are no part of a count's name.
        assert_eq!(anew(&[&two], "s1"), (1, Some(2)));
        assert_eq!(anew(&[&two], "s2"), (1, Some(2)));
        // Red when what is told again is taken for made, or the run does not say what it made.
        let said = kept(&fx, &[&one, &two], Some(("s1", &dir.path))).stderr;
        assert!(
            said.contains(" 0 of 2 count(s) made in 0.0 s, all "),
            "{said}"
        );
        // Red when a binary that keeps nothing keeps a count.
        assert_eq!(
            counted(&fx, &[&one, &one])
                .stderr
                .matches(" anew, ")
                .count(),
            2
        );
    }

    #[test]
    fn a_count_that_read_past_the_tree_and_one_that_failed_are_made_each_time() {
        let (fx, dir) = (Fixture::new(), TempDir::new("wz-counts-").unwrap());
        let by = Some(("s1", dir.path.as_path()));
        let now = fx.commit(&[("lines.txt", Some("now\n"))], &[]);
        for _ in 0..2 {
            // Red when a count is kept whose name does not hold all that decided it.
            assert_eq!(kept(&fx, &[&now], by).stderr.matches(" anew, ").count(), 1);
        }
        let more = fx.commit(&[("lines.txt", Some("more\n"))], &[]);
        for _ in 0..2 {
            // Red when a read the gate does not declare is refused once and then told as a count.
            assert_eq!(kept(&fx, &[&more], by).code, 1);
        }
    }

    #[test]
    fn counts_prints_each_tree_it_was_named_and_what_holds_each_count() {
        let fx = Fixture::new();
        let one = fx.commit(&[("lines.txt", Some("a\n"))], &[]);
        let two = fx.commit(&[("lines.txt", Some("a\nb\n"))], &[]);
        let report = counted(&fx, &[&one, &two]);
        assert_eq!(report.code, 0, "{}", report.stderr);
        let said: Value = serde_json::from_str(&report.stdout).expect("one JSON object");
        let held = |n: usize| json!({"lines_gate": {"lines": {"held": {"lines.txt": n}, "repair": "write fewer", "summed": true, "answers": {"lines.txt": "read"}}}});
        // Red when a tree is counted by the other's content, or left out.
        assert_eq!(said, json!({one.as_str(): held(1), two.as_str(): held(2)}));
    }

    #[test]
    fn counts_prints_nothing_of_a_tree_a_gate_cannot_count() {
        let fx = Fixture::new();
        let none = fx.commit(&[("other.txt", Some("a\n"))], &[]);
        let one = fx.commit(&[("lines.txt", Some("a\n"))], &[]);
        // Red when the tree that was counted is printed: the one that was not would read as none.
        let report = counted(&fx, &[&one, &none]);
        assert_eq!((report.code, report.stdout.as_str()), (1, ""));
        assert!(
            report.stderr.contains(&format!(
                "counts: lines_gate: FAIL -- cannot count {none}: no lines.txt"
            )),
            "{}",
            report.stderr
        );
    }

    #[test]
    fn counts_refuses_a_read_the_gate_does_not_declare_a_tree_that_is_none_and_no_tree() {
        let fx = Fixture::new();
        let more = fx.commit(
            &[("lines.txt", Some("more\n")), ("other.txt", Some("x\n"))],
            &[],
        );
        let report = counted(&fx, &[&more]);
        assert_eq!((report.code, report.stdout.as_str()), (1, ""));
        assert!(
            report.stderr.contains("gate lines_gate read"),
            "{}",
            report.stderr
        );
        assert_eq!(counted(&fx, &["no-such-tree"]).code, 1);
        assert_eq!(counted(&fx, &[]).code, 2);
    }
}

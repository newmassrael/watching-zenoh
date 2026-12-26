// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The files of a tree, enumerated through git, each read and analysed at most once: the one
//! reader of a tree, of a commit (`scripts/lib/git_tree.py`) and of a work tree alike.

use std::cmp::Ordering;
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::fmt;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering as AtomicOrdering};
use std::sync::{Arc, Mutex, OnceLock};

use indexmap::IndexMap;

use crate::cargo_answers::CargoAnswers;
use crate::git::{git, git_line, Batch};
use crate::item_tables::Tables;
use crate::lines::LineIndex;
use crate::modules;
use crate::py;
use crate::pyre::{self, Re};
use crate::readings::Readings;
use crate::shapes::Shapes;
use crate::strip::{strip, Literals};
use crate::syntax::{as_written, Syntax};
use crate::trace::{Read, Tracer, LOCATION};
use crate::type_graph::TypeGraph;

/// Why the corpus could not answer: a git command failed, a file could not be read or parsed.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Error(Arc<str>);

impl Error {
    pub(crate) fn new(message: impl Into<String>) -> Self {
        Error(message.into().into())
    }
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for Error {}

pub type Result<T> = std::result::Result<T, Error>;

/// A git blob id (SHA-1): the content digest of one file, the id `git hash-object` gives it.
#[derive(Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct ObjectId([u8; 20]);

impl ObjectId {
    /// The blob id of `content`, as git computes it.
    pub fn of_blob(content: &[u8]) -> Self {
        let mut hash = sha1_smol::Sha1::new();
        hash.update(format!("blob {}\0", content.len()).as_bytes());
        hash.update(content);
        ObjectId(hash.digest().bytes())
    }

    fn from_hex(hex: &str) -> Option<Self> {
        if hex.len() != 40 {
            return None;
        }
        let mut bytes = [0u8; 20];
        for (i, byte) in bytes.iter_mut().enumerate() {
            *byte = u8::from_str_radix(hex.get(2 * i..2 * i + 2)?, 16).ok()?;
        }
        Some(ObjectId(bytes))
    }
}

impl fmt::Display for ObjectId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.0.iter().try_for_each(|b| write!(f, "{b:02x}"))
    }
}

impl fmt::Debug for ObjectId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt::Display::fmt(self, f)
    }
}

/// Where the bytes of a file come from.
enum Store {
    /// The working tree at `root`.
    WorkTree { root: PathBuf },
    /// The object database of the repository at `root`, through one `git cat-file --batch`.
    Commit {
        root: PathBuf,
        cat: Mutex<Option<Batch>>,
    },
    /// Contents handed in whole.
    Memory,
}

impl Store {
    fn load(&self, path: &str, blob: Option<ObjectId>) -> Result<Vec<u8>> {
        match self {
            Store::WorkTree { root } => std::fs::read(root.join(path))
                .map_err(|e| Error::new(format!("{path}: cannot be read: {e}"))),
            Store::Commit { root, cat } => {
                let blob =
                    blob.ok_or_else(|| Error::new(format!("{path}: the tree names no blob")))?;
                let oid = blob.to_string();
                let mut cat = cat.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
                if cat.is_none() {
                    *cat = Some(Batch::open(root)?);
                }
                match cat.as_mut().expect("opened above").read(&oid) {
                    Ok(Some(data)) => Ok(data),
                    // A batch that answered out of turn is in no known state: it is ended, and
                    // the blob asked of git alone, whose refusal is the error.
                    _ => {
                        *cat = None;
                        git(root, &["cat-file", "blob", &oid])
                    }
                }
            }
            Store::Memory => Err(Error::new(format!("{path}: no content was handed in"))),
        }
    }
}

/// A file's bytes, and its text: the bytes read as UTF-8, an invalid sequence replaced.
struct Content {
    text: String,
    /// The bytes, kept only when they are not valid UTF-8 (otherwise they are `text`).
    invalid: Option<Vec<u8>>,
}

impl Content {
    fn from_bytes(bytes: Vec<u8>) -> Self {
        match String::from_utf8(bytes) {
            Ok(text) => Content {
                text,
                invalid: None,
            },
            Err(e) => {
                let bytes = e.into_bytes();
                Content {
                    text: String::from_utf8_lossy(&bytes).into_owned(),
                    invalid: Some(bytes),
                }
            }
        }
    }

    fn bytes(&self) -> &[u8] {
        self.invalid.as_deref().unwrap_or(self.text.as_bytes())
    }
}

/// One file of a corpus. Each view of it is computed on first use, once.
pub struct SourceFile {
    path: String,
    store: Arc<Store>,
    /// The id its tree names, or the one its bytes hashed to when that was first asked.
    blob: OnceLock<ObjectId>,
    content: OnceLock<Result<Content>>,
    stripped: OnceLock<String>,
    stripped_literals: OnceLock<String>,
    lines: OnceLock<LineIndex>,
    syntax: OnceLock<Result<Syntax>>,
    tables: OnceLock<Result<Tables>>,
    shapes: OnceLock<Result<Shapes>>,
    toml: OnceLock<Result<toml::Table>>,
    json: OnceLock<Result<serde_json::Value>>,
    sha256: OnceLock<String>,
    tracer: Tracer,
    /// Where what the grammar reads of the file is kept ([`Corpus::reading`]).
    readings: Option<Arc<Readings>>,
    /// The traced run that last read the file ([`Tracer::run`]), so a run reading it again and again
    /// records it once; two that read it in turn record it each time, which adds nothing.
    traced: AtomicU64,
}

impl SourceFile {
    fn new(path: String, store: Arc<Store>, blob: Option<ObjectId>, tracer: &Tracer) -> Self {
        SourceFile {
            path,
            store,
            blob: blob.map_or_else(OnceLock::new, OnceLock::from),
            tracer: tracer.clone(),
            readings: None,
            traced: AtomicU64::new(0),
            content: OnceLock::new(),
            stripped: OnceLock::new(),
            stripped_literals: OnceLock::new(),
            lines: OnceLock::new(),
            syntax: OnceLock::new(),
            tables: OnceLock::new(),
            shapes: OnceLock::new(),
            toml: OnceLock::new(),
            json: OnceLock::new(),
            sha256: OnceLock::new(),
        }
    }

    /// The path, relative to the root of the tree, `/`-separated.
    pub fn path(&self) -> &str {
        &self.path
    }

    /// Record a read of the file in the run being traced.
    fn note(&self) {
        let run = self.tracer.run();
        if run != 0 && self.traced.swap(run, AtomicOrdering::Relaxed) != run {
            self.tracer.record(Read::Path(self.path.clone()));
        }
    }

    fn content(&self) -> Result<&Content> {
        self.note();
        self.content
            .get_or_init(|| {
                self.store
                    .load(&self.path, self.blob.get().copied())
                    .map(Content::from_bytes)
            })
            .as_ref()
            .map_err(Clone::clone)
    }

    /// The file's bytes.
    pub fn bytes(&self) -> Result<&[u8]> {
        Ok(self.content()?.bytes())
    }

    /// The file's text: its bytes as UTF-8, an invalid sequence replaced by U+FFFD.
    pub fn text(&self) -> Result<&str> {
        Ok(&self.content()?.text)
    }

    /// The git blob id of the file's content: the one its tree names, or the one its bytes hash
    /// to.
    pub fn blob_id(&self) -> Result<ObjectId> {
        self.note();
        if let Some(blob) = self.blob.get() {
            return Ok(*blob);
        }
        let bytes = self.bytes()?;
        Ok(*self.blob.get_or_init(|| ObjectId::of_blob(bytes)))
    }

    /// The text with comments, and with [`Literals::Blank`] literal bodies, blanked
    /// ([`strip`]).
    pub fn stripped(&self, literals: Literals) -> Result<&str> {
        let text = self.text()?;
        let cell = match literals {
            Literals::Keep => &self.stripped,
            Literals::Blank => &self.stripped_literals,
        };
        Ok(cell.get_or_init(|| strip(text, literals)))
    }

    /// The 1-based line `offset` is on.
    pub fn line_of(&self, offset: usize) -> Result<usize> {
        let text = self.text()?;
        Ok(self
            .lines
            .get_or_init(|| LineIndex::new(text))
            .line_of(offset))
    }

    /// What the file declares ([`Syntax`]); an error when the grammar reads no Rust in it.
    pub fn syntax(&self) -> Result<&Syntax> {
        self.note();
        self.read_kept();
        self.syntax
            .get_or_init(|| {
                Syntax::parse(self.text()?).map_err(|e| {
                    Error::new(format!("{}: the grammar reads no Rust: {e}", self.path))
                })
            })
            .as_ref()
            .map_err(Clone::clone)
    }

    /// What the file holds at its top level as data, and what reads it ([`Tables`]); an error
    /// when the grammar reads no file of items in it.
    pub fn tables(&self) -> Result<&Tables> {
        let text = self.text()?;
        self.tables
            .get_or_init(|| {
                Tables::parse(text).map_err(|e| {
                    Error::new(format!("{}: the grammar reads no Rust: {e}", self.path))
                })
            })
            .as_ref()
            .map_err(Clone::clone)
    }

    /// What the file's types and statics hold, and its aliases ([`Shapes`]); an error when the
    /// grammar reads no Rust in it.
    pub fn shapes(&self) -> Result<&Shapes> {
        self.note();
        self.read_kept();
        self.shapes
            .get_or_init(|| {
                Shapes::parse(self.text()?).map_err(|e| {
                    Error::new(format!("{}: the grammar reads no Rust: {e}", self.path))
                })
            })
            .as_ref()
            .map_err(Clone::clone)
    }

    /// Read what the file declares and what its types hold with one parse, for a run that asks
    /// both: [`SourceFile::syntax`] and [`SourceFile::shapes`] then answer what they would have. An
    /// error is theirs.
    pub fn read_items(&self) -> Result<()> {
        if self.readings.is_none() {
            self.parse_once(self.text()?);
        }
        self.syntax()?;
        self.shapes()?;
        Ok(())
    }

    /// Hold both readings of one parse of `text`, where neither is held and the text is read as it
    /// is written.
    fn parse_once(&self, text: &str) {
        if self.syntax.get().is_none() && self.shapes.get().is_none() && as_written(text) {
            if let Ok(file) = syn::parse_file(text) {
                let _ = self.syntax.set(Ok(Syntax::of_file(&file)));
                let _ = self.shapes.set(Ok(Shapes::of_file(text, &file)));
            }
            // As each reader lets go of the thread's map from spans to the text.
            proc_macro2::extra::invalidate_current_thread_spans();
        }
    }

    /// Hold both readings of the file as they are kept, or make them of one parse to be kept. With
    /// nowhere to keep them, and for a file of whose text one parse does not say both, neither.
    fn read_kept(&self) {
        let Some(readings) = &self.readings else {
            return;
        };
        if self.syntax.get().is_some() || self.shapes.get().is_some() {
            return;
        }
        let Ok(blob) = self.blob_id() else {
            return;
        };
        if let Some((syntax, shapes)) = readings.told(blob) {
            let _ = self.syntax.set(Ok(syntax));
            let _ = self.shapes.set(Ok(shapes));
            return;
        }
        if let Ok(text) = self.text() {
            self.parse_once(text);
        }
        if let (Some(Ok(syntax)), Some(Ok(shapes))) = (self.syntax.get(), self.shapes.get()) {
            readings.made(blob, syntax, shapes);
        }
    }

    /// The file read as TOML the way `tomllib.load` reads it: the bytes must be UTF-8, and every
    /// table keeps its keys in the order the file states them.
    pub fn toml(&self) -> Result<&toml::Table> {
        let bytes = self.bytes()?;
        self.toml
            .get_or_init(|| {
                let text = std::str::from_utf8(bytes)
                    .map_err(|e| Error::new(format!("{}: is not UTF-8: {e}", self.path)))?;
                text.parse::<toml::Table>()
                    .map_err(|e| Error::new(format!("{}: is not TOML: {e}", self.path)))
            })
            .as_ref()
            .map_err(Clone::clone)
    }

    /// The file read as JSON the way `json.loads` reads its bytes ([`crate::py::json_loads`]):
    /// the codec its BOM or its zero bytes name, every object's keys in the order the file
    /// states them, a key stated twice keeping its first place and its last value, and every
    /// number its text.
    pub fn json(&self) -> Result<&serde_json::Value> {
        let bytes = self.bytes()?;
        self.json
            .get_or_init(|| {
                crate::py::json_loads(bytes)
                    .map_err(|e| Error::new(format!("{}: is not JSON: {e}", self.path)))
            })
            .as_ref()
            .map_err(Clone::clone)
    }

    /// `hashlib.sha256(bytes).hexdigest()` of the file's bytes, computed once.
    pub fn sha256(&self) -> Result<&str> {
        let bytes = self.bytes()?;
        Ok(self.sha256.get_or_init(|| crate::py::sha256_hex(bytes)))
    }
}

/// What one cargo run (`cargo metadata`, `cargo tree`) printed, as a Python gate's
/// `subprocess.run(..., text=True)` hands it back: both streams decoded with universal newlines,
/// and the exit code.
#[derive(Debug)]
pub struct CargoRun {
    /// The exit code; none when a signal ended cargo.
    pub code: Option<i32>,
    pub stdout: String,
    pub stderr: String,
    json: OnceLock<std::result::Result<serde_json::Value, String>>,
}

/// The run of `cargo metadata`, by the name its ports know.
pub type CargoMetadata = CargoRun;

impl CargoRun {
    /// `json.loads(stdout)` of a run that prints JSON, keys in cargo's order; parsed once.
    pub fn json(&self) -> std::result::Result<&serde_json::Value, String> {
        self.json
            .get_or_init(|| serde_json::from_str(&self.stdout).map_err(|e| e.to_string()))
            .as_ref()
            .map_err(Clone::clone)
    }
}

/// A cargo run a corpus holds: its subcommand, the directory it runs in and its arguments.
type CargoKey = (&'static str, String, Vec<String>);

/// Each run asked of a corpus, answered once.
type CargoRuns = HashMap<CargoKey, Arc<OnceLock<Result<Arc<CargoRun>>>>>;

/// Each tree outside the repository asked of a process, read once.
type Externals = HashMap<PathBuf, Arc<OnceLock<Result<Arc<Corpus>>>>>;

static EXTERNAL: OnceLock<Mutex<Externals>> = OnceLock::new();

/// For each subcommand asked of a corpus of the object store, once: whether cargo run in the work
/// tree at its root reads there what it would read of the tree ([`Corpus::cargo_reads_the_tree`]).
type CargoInputs = HashMap<&'static str, Arc<OnceLock<Result<()>>>>;

/// How a file decides what cargo answers of the workspaces around it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum CargoRead {
    /// By its bytes: a manifest, a lock file, a configuration, a toolchain pin.
    Bytes,
    /// By being there: a target cargo finds with no manifest naming it.
    Presence,
}

/// The directories of a package whose files `cargo metadata` lists as targets of their own.
const LISTED_TARGET_DIRS: [&str; 3] = ["examples", "tests", "benches"];

/// How the file at `path` decides what `cargo <subcommand>` answers; none for a file it does not
/// read. A library, a program and a build script are found by every subcommand, since a package
/// with none is refused and one a dependency names has to have a library; only `metadata` lists
/// the examples, tests and benches it finds. A target a manifest names by its path is read with
/// the manifest's bytes.
pub(crate) fn cargo_read(subcommand: &str, path: &str) -> Option<CargoRead> {
    let mut up = path.rsplit('/');
    let name = up.next().unwrap_or("");
    let (dir, above, further) = (up.next(), up.next(), up.next());
    if matches!(
        name,
        "Cargo.toml" | "Cargo.lock" | "rust-toolchain" | "rust-toolchain.toml"
    ) || (matches!(name, "config" | "config.toml") && dir == Some(".cargo"))
    {
        return Some(CargoRead::Bytes);
    }
    if !name.ends_with(".rs") {
        return None;
    }
    let listed = |d: Option<&str>| {
        subcommand == "metadata" && d.is_some_and(|d| LISTED_TARGET_DIRS.contains(&d))
    };
    let found = name == "build.rs"
        || (dir == Some("src") && matches!(name, "lib.rs" | "main.rs"))
        || (dir == Some("bin") && above == Some("src"))
        || (name == "main.rs" && above == Some("bin") && further == Some("src"))
        || listed(dir)
        || (name == "main.rs" && listed(above));
    found.then_some(CargoRead::Presence)
}

/// The pathspecs of every file [`cargo_read`] answers for `subcommand`, and of more: git
/// narrows its listing by them, and [`cargo_read`] decides.
pub(crate) fn cargo_pathspecs(subcommand: &str) -> Vec<String> {
    let mut specs: Vec<String> = [
        "**/Cargo.toml",
        "**/Cargo.lock",
        "**/rust-toolchain",
        "**/rust-toolchain.toml",
        "**/.cargo/config",
        "**/.cargo/config.toml",
        "**/build.rs",
        "**/src/lib.rs",
        "**/src/main.rs",
        "**/src/bin/*.rs",
        "**/src/bin/*/main.rs",
    ]
    .iter()
    .map(|glob| format!(":(glob){glob}"))
    .collect();
    if subcommand == "metadata" {
        for dir in LISTED_TARGET_DIRS {
            specs.push(format!(":(glob)**/{dir}/*.rs"));
            specs.push(format!(":(glob)**/{dir}/*/main.rs"));
        }
    }
    specs
}

/// A type graph and what it was read from.
type GraphRead = (Arc<TypeGraph>, BTreeSet<Read>);

/// Each submodule asked of a corpus, read once.
type Submodules = HashMap<String, Arc<OnceLock<Result<Option<Arc<Corpus>>>>>>;

/// One path of a tree's listing.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Entry {
    /// A file, with its mode (`100644`, `100755`, `120000`).
    Blob { mode: String },
    /// A submodule, with the commit the tree records for it.
    Gitlink { commit: String },
}

impl Entry {
    /// The mode git lists the path with.
    pub fn mode(&self) -> &str {
        match self {
            Entry::Blob { mode } => mode,
            Entry::Gitlink { .. } => GITLINK_MODE,
        }
    }

    /// Whether the path is a file of this tree (not a submodule's).
    pub fn is_blob(&self) -> bool {
        matches!(self, Entry::Blob { .. })
    }
}

pub(crate) const GITLINK_MODE: &str = "160000";

/// What a corpus of the object store was read from: a tree object, of a commit or of none.
struct Revision {
    commit: Option<String>,
    tree: String,
}

/// The files of a tree.
///
/// The population is the content a commit carries, since a gate judges what will land. A work
/// tree is its tracked files (the index, so a staged addition too) with their working-tree
/// content; a file git does not track, ignored or not, is no part of it. A commit is the blobs
/// of its tree object. Either way the population is what git says it is, so a build directory
/// or a scratch file never enters it.
pub struct Corpus {
    root: Option<PathBuf>,
    revision: Option<Revision>,
    /// Every path, a submodule's gitlink too, in git's order (bytewise, as `ls-tree -r` lists).
    entries: IndexMap<String, Entry>,
    files: Vec<SourceFile>,
    index: HashMap<String, usize>,
    test_only: Mutex<HashMap<String, Arc<BTreeSet<String>>>>,
    graphs: Mutex<HashMap<BTreeSet<String>, GraphRead>>,
    cargo: Mutex<CargoRuns>,
    cargo_inputs: Mutex<CargoInputs>,
    cargo_answers: Option<CargoAnswers>,
    submodules: Mutex<Submodules>,
    tracer: Tracer,
}

impl Corpus {
    /// The work tree of the repository whose top level is `root`: every path of the index,
    /// read from the disk, except one deleted from the disk.
    pub fn work_tree(root: &Path) -> Result<Corpus> {
        let format = git(root, &["rev-parse", "--show-object-format"])?;
        if String::from_utf8_lossy(&format).trim() != "sha1" {
            return Err(Error::new(format!(
                "{}: only a SHA-1 repository is read",
                root.display()
            )));
        }
        let staged = git(root, &["ls-files", "-z", "--stage"])?;
        let deleted = git(root, &["ls-files", "-z", "--deleted"])?;
        let deleted: BTreeSet<String> = entries(&deleted).collect();
        let mut listed: BTreeMap<String, Entry> = BTreeMap::new();
        for record in entries(&staged) {
            // `<mode> <id> <stage>\t<path>`.
            let Some((meta, path)) = record.split_once('\t') else {
                continue;
            };
            if deleted.contains(path) {
                continue;
            }
            let mut meta = meta.split(' ');
            let (mode, id) = (meta.next().unwrap_or(""), meta.next().unwrap_or(""));
            let entry = if mode == GITLINK_MODE {
                Entry::Gitlink {
                    commit: id.to_string(),
                }
            } else {
                Entry::Blob {
                    mode: mode.to_string(),
                }
            };
            listed.insert(path.to_string(), entry);
        }
        let store = Arc::new(Store::WorkTree {
            root: root.to_path_buf(),
        });
        let tracer = Tracer::default();
        let files = listed
            .iter()
            .filter(|(_, entry)| entry.is_blob())
            .map(|(path, _)| SourceFile::new(path.clone(), Arc::clone(&store), None, &tracer))
            .collect();
        Ok(Corpus::of(
            Some(root.to_path_buf()),
            None,
            listed.into_iter().collect(),
            files,
            tracer,
        ))
    }

    /// A tree outside the repository (the pinned upstream zenoh checkout), read once per root
    /// per process; which root to read is the caller's question. A root that is the top level
    /// of a git checkout is read as [`Corpus::work_tree`] reads one. Any other directory is
    /// every file under it, found by a walk of the disk that skips `.git` and does not descend
    /// through a symbolic link to a directory; a symbolic link to a file is listed with mode
    /// `120000` and read through.
    pub fn external(root: &Path) -> Result<Arc<Corpus>> {
        let key = std::fs::canonicalize(root).unwrap_or_else(|_| root.to_path_buf());
        let cell = {
            let mut memo = EXTERNAL
                .get_or_init(|| Mutex::new(HashMap::new()))
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            Arc::clone(memo.entry(key.clone()).or_default())
        };
        cell.get_or_init(|| Ok(Arc::new(Corpus::directory(&key)?)))
            .clone()
    }

    /// The tree at `root`, whatever holds it: [`Corpus::work_tree`] when `root` is the top level
    /// of a git checkout, else every file under it by a walk of the disk ([`Corpus::external`]).
    /// An archive of a commit unpacked into a directory holds exactly that commit's tracked files,
    /// so the walk reads the population the checkout of the commit would give.
    pub fn directory(root: &Path) -> Result<Corpus> {
        if is_checkout_top(root) {
            Corpus::work_tree(root)
        } else {
            Corpus::walk(root)
        }
    }

    /// Every file under `root`, by a walk of the disk ([`Corpus::external`]).
    fn walk(root: &Path) -> Result<Corpus> {
        let unreadable = |path: &Path, e: std::io::Error| {
            Error::new(format!("{}: cannot be read: {e}", path.display()))
        };
        let mut listed: BTreeMap<String, Entry> = BTreeMap::new();
        let mut pending = vec![(root.to_path_buf(), String::new())];
        while let Some((dir, prefix)) = pending.pop() {
            for entry in std::fs::read_dir(&dir).map_err(|e| unreadable(&dir, e))? {
                let entry = entry.map_err(|e| unreadable(&dir, e))?;
                let name = entry.file_name().to_string_lossy().into_owned();
                if name == ".git" {
                    continue;
                }
                let path = if prefix.is_empty() {
                    name
                } else {
                    format!("{prefix}/{name}")
                };
                let kind = entry
                    .file_type()
                    .map_err(|e| unreadable(&entry.path(), e))?;
                if kind.is_dir() {
                    pending.push((entry.path(), path));
                } else if kind.is_symlink() && entry.path().is_dir() {
                    continue;
                } else {
                    let mode = disk_mode(&entry.path());
                    listed.insert(path, Entry::Blob { mode });
                }
            }
        }
        let store = Arc::new(Store::WorkTree {
            root: root.to_path_buf(),
        });
        let tracer = Tracer::default();
        let files = listed
            .keys()
            .map(|path| SourceFile::new(path.clone(), Arc::clone(&store), None, &tracer))
            .collect();
        Ok(Corpus::of(
            Some(root.to_path_buf()),
            None,
            listed.into_iter().collect(),
            files,
            tracer,
        ))
    }

    /// The tree of commit `rev` in the repository at `root` (`git_tree.GitTree`).
    pub fn commit(root: &Path, rev: &str) -> Result<Corpus> {
        let commit = git_line(
            root,
            &[
                "rev-parse",
                "--verify",
                "--quiet",
                &format!("{rev}^{{commit}}"),
            ],
        )?;
        let tree = git_line(root, &["rev-parse", &format!("{commit}^{{tree}}")])?;
        Corpus::listed(
            root,
            Revision {
                commit: Some(commit),
                tree,
            },
        )
    }

    /// The tree object `id` of the repository at `root`, of no commit: what `git write-tree`
    /// answers of an index is the tree of the commit about to be made.
    pub fn tree(root: &Path, id: &str) -> Result<Corpus> {
        let tree = git_line(
            root,
            &[
                "rev-parse",
                "--verify",
                "--quiet",
                &format!("{id}^{{tree}}"),
            ],
        )?;
        Corpus::listed(root, Revision { commit: None, tree })
    }

    /// The blobs and the gitlinks of the tree object of `revision`.
    fn listed(root: &Path, revision: Revision) -> Result<Corpus> {
        let listing = git(
            root,
            &["ls-tree", "-r", "-z", "--full-tree", &revision.tree],
        )?;
        let store = Arc::new(Store::Commit {
            root: root.to_path_buf(),
            cat: Mutex::new(None),
        });
        let tracer = Tracer::default();
        let mut listed = IndexMap::new();
        let mut files = Vec::new();
        for record in entries(&listing) {
            // `<mode> <type> <id>\t<path>`.
            let Some((meta, path)) = record.split_once('\t') else {
                continue;
            };
            let fields: Vec<&str> = meta.split_whitespace().collect();
            let Some(&mode) = fields.first() else {
                continue;
            };
            let id = match fields.get(1) {
                Some(&("blob" | "commit" | "tree")) => fields.get(2),
                other => other,
            }
            .copied()
            .unwrap_or("");
            if mode == GITLINK_MODE {
                listed.insert(
                    path.to_string(),
                    Entry::Gitlink {
                        commit: id.to_string(),
                    },
                );
                continue;
            }
            let blob = ObjectId::from_hex(id).ok_or_else(|| {
                Error::new(format!("git ls-tree: {record:?} names no SHA-1 blob"))
            })?;
            listed.insert(
                path.to_string(),
                Entry::Blob {
                    mode: mode.to_string(),
                },
            );
            files.push(SourceFile::new(
                path.to_string(),
                Arc::clone(&store),
                Some(blob),
                &tracer,
            ));
        }
        Ok(Corpus::of(
            Some(root.to_path_buf()),
            Some(revision),
            listed,
            files,
            tracer,
        ))
    }

    /// A corpus of the files handed in, each path relative and `/`-separated.
    pub fn in_memory<I, P, T>(files: I) -> Corpus
    where
        I: IntoIterator<Item = (P, T)>,
        P: Into<String>,
        T: Into<String>,
    {
        let store = Arc::new(Store::Memory);
        let tracer = Tracer::default();
        let files: Vec<SourceFile> = files
            .into_iter()
            .map(|(path, text)| {
                let file = SourceFile::new(path.into(), Arc::clone(&store), None, &tracer);
                let _ = file.content.set(Ok(Content {
                    text: text.into(),
                    invalid: None,
                }));
                file
            })
            .collect();
        let listed: BTreeMap<String, Entry> = files
            .iter()
            .map(|file| {
                let mode = "100644".to_string();
                (file.path.clone(), Entry::Blob { mode })
            })
            .collect();
        Corpus::of(None, None, listed.into_iter().collect(), files, tracer)
    }

    fn of(
        root: Option<PathBuf>,
        revision: Option<Revision>,
        mut entries: IndexMap<String, Entry>,
        mut files: Vec<SourceFile>,
        tracer: Tracer,
    ) -> Corpus {
        // The order every lister of git gives; `Corpus::under` counts on it.
        entries.sort_keys();
        files.sort_by(|a, b| path_order(&a.path, &b.path));
        files.dedup_by(|a, b| a.path == b.path);
        let index = files
            .iter()
            .enumerate()
            .map(|(i, file)| (file.path.clone(), i))
            .collect();
        Corpus {
            root,
            revision,
            entries,
            files,
            index,
            test_only: Mutex::new(HashMap::new()),
            graphs: Mutex::new(HashMap::new()),
            cargo: Mutex::new(HashMap::new()),
            cargo_inputs: Mutex::new(HashMap::new()),
            cargo_answers: None,
            submodules: Mutex::new(HashMap::new()),
            tracer,
        }
    }

    /// The corpus with every read of it recorded by `tracer` ([`crate::trace`]) in place of
    /// the tracer it was read with, which no one else holds.
    pub fn traced(mut self, tracer: Tracer) -> Corpus {
        for file in &mut self.files {
            file.tracer = tracer.clone();
            file.traced = AtomicU64::new(0);
        }
        self.tracer = tracer;
        self
    }

    /// The corpus with what `cargo tree` answers it read from `answers` and kept there
    /// ([`crate::cargo_answers`]); with None every run asks cargo.
    pub fn keeping(mut self, answers: Option<CargoAnswers>) -> Corpus {
        self.cargo_answers = answers;
        self
    }

    /// The corpus with what the grammar reads of its files told by `readings`, and given to it
    /// ([`crate::readings`]); with None every file is parsed.
    pub fn reading(mut self, readings: Option<Arc<Readings>>) -> Corpus {
        for file in &mut self.files {
            file.readings.clone_from(&readings);
        }
        self
    }

    /// What records the reads of this corpus.
    pub fn tracer(&self) -> &Tracer {
        &self.tracer
    }

    /// The top level of the repository read; none for a corpus handed in whole.
    pub fn root(&self) -> Option<&Path> {
        self.tracer.record(Read::Outside(LOCATION.to_string()));
        self.root.as_deref()
    }

    /// The commit a corpus of a commit was read from, as `rev-parse` names it.
    pub fn commit_id(&self) -> Option<&str> {
        self.revision.as_ref().and_then(|r| r.commit.as_deref())
    }

    /// The tree object a corpus of a commit, or of a tree object, was read from.
    pub fn tree_id(&self) -> Option<&str> {
        self.revision.as_ref().map(|r| r.tree.as_str())
    }

    /// Every path of the tree, a submodule's gitlink too, in git's order.
    pub fn entries(&self) -> &IndexMap<String, Entry> {
        self.tracer.record(Read::Listing(String::new()));
        &self.entries
    }

    /// The object id of `path`: a file's blob id ([`SourceFile::blob_id`]), a gitlink's
    /// commit; none for a path the tree does not have.
    pub fn oid(&self, path: &str) -> Result<Option<String>> {
        self.tracer.record(Read::Path(path.to_string()));
        match self.entries.get(path) {
            None => Ok(None),
            Some(Entry::Gitlink { commit }) => Ok(Some(commit.clone())),
            Some(Entry::Blob { .. }) => match self.file(path) {
                Some(file) => Ok(Some(file.blob_id()?.to_string())),
                None => Ok(None),
            },
        }
    }

    /// The bytes of the file at `path`; none for a path that is no file of the tree.
    pub fn read(&self, path: &str) -> Result<Option<&[u8]>> {
        self.file(path).map(SourceFile::bytes).transpose()
    }

    /// The text of the file at `path` (its bytes as UTF-8, an invalid sequence replaced); none
    /// for a path that is no file of the tree.
    pub fn text(&self, path: &str) -> Result<Option<&str>> {
        self.file(path).map(SourceFile::text).transpose()
    }

    /// The sorted paths `pattern` matches ([`glob_regex`]).
    pub fn glob(&self, pattern: &str) -> std::result::Result<Vec<String>, String> {
        let rx = glob_regex(pattern)?;
        self.tracer.record(Read::Matching(pattern.to_string()));
        let mut out: Vec<String> = self
            .entries
            .keys()
            .filter(|p| rx.fullmatch(p).is_some())
            .cloned()
            .collect();
        out.sort();
        Ok(out)
    }

    /// The globs `patterns` ([`glob_regex`]), each a listing of the names it matches: a name no one of
    /// them matches is not read. Where one is no glob the whole tree is listed, and None is given.
    fn matching(&self, patterns: &[impl AsRef<str>]) -> Option<Vec<Re>> {
        let globs: Option<Vec<Re>> = patterns
            .iter()
            .map(|p| glob_regex(p.as_ref()).ok())
            .collect();
        if globs.is_none() {
            self.tracer.record(Read::Listing(String::new()));
        } else {
            for pattern in patterns {
                let pattern = pattern.as_ref().to_string();
                self.tracer.record(Read::Matching(pattern));
            }
        }
        globs
    }

    /// Those of [`Corpus::files`] whose path one of the globs `patterns` matches. A reader that names
    /// what it is about so is not asked again for a file of another kind that comes or goes.
    pub fn files_in(&self, patterns: &[impl AsRef<str>]) -> impl Iterator<Item = &SourceFile> {
        let globs = self.matching(patterns);
        self.files
            .iter()
            .filter(move |file| matches_any(globs.as_deref(), &file.path))
    }

    /// Those of [`Corpus::entries`] whose path one of the globs `patterns` matches.
    pub fn entries_in(
        &self,
        patterns: &[impl AsRef<str>],
    ) -> impl Iterator<Item = (&String, &Entry)> {
        let globs = self.matching(patterns);
        self.entries
            .iter()
            .filter(move |(path, _)| matches_any(globs.as_deref(), path))
    }

    /// Whether the tree holds `path`, a file or a submodule.
    pub fn holds(&self, path: &str) -> bool {
        self.tracer.record(Read::Path(path.to_string()));
        self.entries.contains_key(path)
    }

    /// Whether the tree holds a path under the directory `dir`.
    pub fn holds_under(&self, dir: &str) -> bool {
        let dir = dir.trim_end_matches('/');
        self.tracer.record(Read::Below(dir.to_string()));
        let prefix = format!("{dir}/");
        let first = self.entries.partition_point(|p, _| *p < prefix);
        let next = self.entries.get_index(first);
        next.is_some_and(|(path, _)| path.starts_with(&prefix))
    }

    /// Every path below `directory` ("" is the root), sorted.
    pub fn under(&self, directory: &str) -> Vec<String> {
        self.tracer
            .record(Read::Listing(directory.trim_end_matches('/').to_string()));
        if directory.is_empty() {
            return self.entries.keys().cloned().collect();
        }
        // The paths below a directory are one run of the sorted paths: a reader asks of
        // thousands of places that may be one.
        let prefix = format!("{}/", directory.trim_end_matches('/'));
        let first = self.entries.partition_point(|p, _| *p < prefix);
        self.entries
            .iter()
            .skip(first)
            .map(|(p, _)| p)
            .take_while(|p| p.starts_with(&prefix))
            .cloned()
            .collect()
    }

    /// `{path: commit}` of every submodule gitlink, in git's order.
    pub fn gitlinks(&self) -> IndexMap<String, String> {
        self.tracer.record(Read::Listing(String::new()));
        self.entries
            .iter()
            .filter_map(|(path, entry)| match entry {
                Entry::Gitlink { commit } => Some((path.clone(), commit.clone())),
                Entry::Blob { .. } => None,
            })
            .collect()
    }

    /// The tree of the submodule whose gitlink is `path` (`vendor/zenoh-pico`), as a corpus of
    /// its own: the blobs of the submodule's own HEAD, its own tracked set, which is what the
    /// gitlink records when the superproject commits it. The checkout is the one under this
    /// corpus's root, whatever commit this tree's gitlink names. None when the tree has no
    /// gitlink at `path` or the submodule is not checked out (its directory is not the top level
    /// of a checkout), so a gate can say "not checked out" where its script does. Read once per
    /// path per corpus.
    pub fn submodule(&self, path: &str) -> Result<Option<Arc<Corpus>>> {
        self.tracer.record(Read::Path(path.to_string()));
        let Some(root) = &self.root else {
            return Ok(None);
        };
        if !matches!(self.entries.get(path), Some(Entry::Gitlink { .. })) {
            return Ok(None);
        }
        // The checkout is read, whatever commit the gitlink the tree holds names.
        self.tracer
            .record(Read::Outside(format!("the checkout of {path}")));
        let cell = {
            let mut memo = self
                .submodules
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            Arc::clone(memo.entry(path.to_string()).or_default())
        };
        cell.get_or_init(|| {
            let dir = root.join(path);
            if !is_checkout_top(&dir) {
                return Ok(None);
            }
            Corpus::commit(&dir, "HEAD").map(|corpus| Some(Arc::new(corpus)))
        })
        .clone()
    }

    /// The file at `path` read as TOML ([`SourceFile::toml`]), once; none for a path that is no
    /// file of the tree.
    pub fn toml(&self, path: &str) -> Result<Option<&toml::Table>> {
        self.file(path).map(SourceFile::toml).transpose()
    }

    /// The file at `path` read as JSON ([`SourceFile::json`]), once; none for a path that is no
    /// file of the tree.
    pub fn json(&self, path: &str) -> Result<Option<&serde_json::Value>> {
        self.file(path).map(SourceFile::json).transpose()
    }

    /// The SHA-256 of the file at `path` ([`SourceFile::sha256`]); none for a path that is no
    /// file of the tree.
    pub fn sha256(&self, path: &str) -> Result<Option<&str>> {
        self.file(path).map(SourceFile::sha256).transpose()
    }

    /// `cargo metadata <args>` run in `dir` (relative to the root, "" for the root itself), run
    /// at most once per corpus for one directory and one argument list: every gate of a process
    /// that asks the same question shares one answer. A run that cargo refuses is an answer too
    /// (its `code` and `stderr`). Cargo runs in the work tree at the root; a corpus of a commit
    /// or of a tree object is answered there when every file cargo reads is there as the tree has
    /// it, its other files aside. The error is a corpus that has no root, a tree whose
    /// files cargo reads the work tree does not have as it does (the first such path named), or a
    /// cargo that could not be started.
    pub fn cargo_metadata(&self, dir: &str, args: &[&str]) -> Result<Arc<CargoMetadata>> {
        self.cargo("metadata", dir, args)
    }

    /// `cargo tree <args>` run in `dir`, held as [`Corpus::cargo_metadata`] holds its runs:
    /// once per corpus for one directory and one argument list, a refusal being an answer too. A
    /// corpus [`Corpus::keeping`] answers reads one kept, whose `stderr` is empty: what cargo says
    /// there of a run that passed (a lock it waited for) is no part of its answer.
    pub fn cargo_tree(&self, dir: &str, args: &[&str]) -> Result<Arc<CargoRun>> {
        self.cargo("tree", dir, args)
    }

    fn cargo(&self, subcommand: &'static str, dir: &str, args: &[&str]) -> Result<Arc<CargoRun>> {
        self.tracer.record(Read::Graph(dir.to_string()));
        let key: CargoKey = (
            subcommand,
            dir.to_string(),
            args.iter().map(|arg| arg.to_string()).collect(),
        );
        let cell = {
            let mut runs = self
                .cargo
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            Arc::clone(runs.entry(key).or_default())
        };
        cell.get_or_init(|| self.run_cargo(subcommand, dir, args).map(Arc::new))
            .clone()
    }

    fn run_cargo(&self, subcommand: &'static str, dir: &str, args: &[&str]) -> Result<CargoRun> {
        let Some(root) = &self.root else {
            return Err(Error::new(format!(
                "cargo {subcommand} reads a work tree, and this corpus has none"
            )));
        };
        if let Some(revision) = &self.revision {
            self.cargo_reads_the_tree(root, &revision.tree, subcommand)?;
        }
        let cwd = if dir.is_empty() {
            root.clone()
        } else {
            root.join(dir)
        };
        let kept = self
            .cargo_answers
            .as_ref()
            .filter(|_| subcommand == "tree")
            .and_then(|answers| Some((answers, answers.key(root, &cwd, args)?)));
        let printed = |stdout: String| CargoRun {
            code: Some(0),
            stdout,
            stderr: String::new(),
            json: OnceLock::new(),
        };
        if let Some(stdout) = kept.as_ref().and_then(|(a, key)| a.read(root, key)) {
            return Ok(printed(stdout));
        }
        let done = std::process::Command::new("cargo")
            .arg(subcommand)
            .args(args)
            .current_dir(&cwd)
            .stdin(std::process::Stdio::null())
            .output()
            .map_err(|e| Error::new(format!("cargo {subcommand} in {}: {e}", cwd.display())))?;
        let text = |bytes: &[u8]| py::universal_newlines(&py::decode_replace(bytes));
        if let (Some((answers, key)), Some(0)) = (&kept, done.status.code()) {
            answers.write(root, &cwd, key, &text(&done.stdout));
        }
        Ok(CargoRun {
            code: done.status.code(),
            stdout: text(&done.stdout),
            stderr: text(&done.stderr),
            json: OnceLock::new(),
        })
    }

    /// Whether `cargo <subcommand>` run in the work tree at `root` answers for the tree object
    /// `tree` this corpus was read from, decided once per subcommand: every file whose bytes it
    /// reads ([`cargo_read`]) is there as the blob the tree holds, and every file whose presence
    /// it reads is in both or in neither. What cargo prints depends on nothing else of the tree, so
    /// a commit whose sources only differ from the work tree's is answered by it. A file the work
    /// tree ignores is not looked for, and a submodule is its checkout, as [`Corpus::submodule`]
    /// reads it. The error names the first path, in path order, where the two part.
    fn cargo_reads_the_tree(
        &self,
        root: &Path,
        tree: &str,
        subcommand: &'static str,
    ) -> Result<()> {
        let cell = {
            let mut asked = self
                .cargo_inputs
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            Arc::clone(asked.entry(subcommand).or_default())
        };
        cell.get_or_init(|| self.compare_cargo_reads(root, tree, subcommand))
            .clone()
    }

    fn compare_cargo_reads(&self, root: &Path, tree: &str, subcommand: &'static str) -> Result<()> {
        let mut held: BTreeMap<&str, (CargoRead, Option<ObjectId>)> = BTreeMap::new();
        for (path, entry) in &self.entries {
            if !entry.is_blob() {
                continue;
            }
            if let Some(read) = cargo_read(subcommand, path) {
                let blob = self
                    .index
                    .get(path)
                    .and_then(|&i| self.files[i].blob.get().copied());
                held.insert(path.as_str(), (read, blob));
            }
        }
        let specs = cargo_pathspecs(subcommand);
        let mut args = vec![
            "ls-files",
            "-z",
            "--cached",
            "--others",
            "--exclude-standard",
            "--",
        ];
        args.extend(specs.iter().map(String::as_str));
        let listed = git(root, &args)?;
        // The index lists a file deleted from the disk too: the work tree is what is on it.
        let there: BTreeSet<String> = entries(&listed)
            .filter(|path| cargo_read(subcommand, path).is_some())
            .filter(|path| root.join(path).symlink_metadata().is_ok())
            .collect();
        let mut parted: BTreeMap<String, &str> = BTreeMap::new();
        for path in &there {
            if !held.contains_key(path.as_str()) {
                parted.insert(path.clone(), "is in the work tree and not in the tree");
            }
        }
        let mut compared: Vec<(&str, Option<ObjectId>)> = Vec::new();
        for (&path, &(read, blob)) in &held {
            if !there.contains(path) {
                parted.insert(path.to_string(), "is in the tree and not in the work tree");
            } else if read == CargoRead::Bytes {
                compared.push((path, blob));
            }
        }
        if !compared.is_empty() {
            // The id git would store each file under, its attributes' filters applied.
            let mut args = vec!["hash-object", "--"];
            args.extend(compared.iter().map(|&(path, _)| path));
            let hashed = git(root, &args)?;
            let ids: Vec<Option<ObjectId>> = String::from_utf8_lossy(&hashed)
                .lines()
                .map(|line| ObjectId::from_hex(line.trim()))
                .collect();
            if ids.len() != compared.len() {
                return Err(Error::new(format!(
                    "git hash-object in {} named {} id(s) for {} file(s)",
                    root.display(),
                    ids.len(),
                    compared.len()
                )));
            }
            for ((path, blob), id) in compared.into_iter().zip(ids) {
                if blob.is_none() || id != blob {
                    parted.insert(
                        path.to_string(),
                        "in the work tree is not the blob the tree holds",
                    );
                }
            }
        }
        let Some((path, why)) = parted.iter().min_by(|a, b| path_order(a.0, b.0)) else {
            return Ok(());
        };
        let more = match parted.len() {
            1 => String::new(),
            n => format!(" ({} more path(s) part)", n - 1),
        };
        Err(Error::new(format!(
            "cargo {subcommand} runs in the work tree at {}, which is not tree {tree} where cargo \
             reads: {path} {why}{more}",
            root.display()
        )))
    }

    /// Every file, ordered by path component by component.
    pub fn files(&self) -> &[SourceFile] {
        self.tracer.record(Read::Listing(String::new()));
        &self.files
    }

    /// The file at `path`.
    pub fn file(&self, path: &str) -> Option<&SourceFile> {
        self.tracer.record(Read::Path(path.to_string()));
        self.index.get(path).map(|&i| &self.files[i])
    }

    /// Every `.rs` file under the directory `dir`, in the corpus's order.
    pub fn rust_sources(&self, dir: &str) -> Vec<&SourceFile> {
        let dir = dir.trim_end_matches('/');
        self.tracer.record(Read::Matching(format!("{dir}/**/*.rs")));
        let prefix = format!("{dir}/");
        self.files
            .iter()
            .filter(|file| file.path.starts_with(&prefix) && file.path.ends_with(".rs"))
            .collect()
    }

    /// The file the module path at the head of `path` opens, with how many of its segments that
    /// path is: `path` is one a `use` of the file at `from` writes from `crate`, `self` or `super`,
    /// and what follows is the item it names there.
    pub fn opened_module(&self, from: &str, path: &[String]) -> Option<(String, usize)> {
        modules::opened(self, from, path)
    }

    /// Every file that exists only in a test build, of those the `.rs` files under `dir`
    /// reach through their module declarations: a module a test-only node declares, and every
    /// module such a file declares, transitively. Computed once per `dir` outside a traced run.
    pub fn test_only_files(&self, dir: &str) -> Result<Arc<BTreeSet<String>>> {
        if self.tracer.run() != 0 {
            // A traced run reads the files again, from their parse, so it records what the
            // answer was read from.
            return self.find_test_only_files(dir).map(Arc::new);
        }
        let mut memo = self
            .test_only
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        if let Some(found) = memo.get(dir) {
            return Ok(Arc::clone(found));
        }
        let found = Arc::new(self.find_test_only_files(dir)?);
        memo.insert(dir.to_string(), Arc::clone(&found));
        Ok(found)
    }

    /// The type graph of `crates` ([`TypeGraph::read`]), read once of this tree. A traced run it is
    /// handed to records what it was read from. What its types hold is of one asking
    /// ([`TypeGraph::holdings`]), so who asks that reads a graph of its own.
    pub fn type_graph(
        &self,
        crates: &BTreeSet<String>,
    ) -> std::result::Result<Arc<TypeGraph>, String> {
        let mut held = self
            .graphs
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        if let Some((graph, reads)) = held.get(crates) {
            for read in reads {
                self.tracer.record(read.clone());
            }
            return Ok(Arc::clone(graph));
        }
        let (graph, reads) = self.tracer.recorded(|| TypeGraph::read(self, crates));
        let graph = Arc::new(graph?);
        held.insert(crates.clone(), (Arc::clone(&graph), reads));
        Ok(graph)
    }

    fn find_test_only_files(&self, dir: &str) -> Result<BTreeSet<String>> {
        let roots = self.rust_sources(dir);
        for parsed in self.par_map(&roots, |file| file.syntax().map(|_| ())) {
            parsed?;
        }
        modules::test_only_files(self, &roots)
    }

    /// `f` of every file of `files`, in their order, over the workers the run is given
    /// ([`crate::jobs::jobs`]).
    pub fn par_map<'a, T, F>(&'a self, files: &[&'a SourceFile], f: F) -> Vec<T>
    where
        T: Send,
        F: Fn(&'a SourceFile) -> T + Sync,
    {
        crate::jobs::par_map(files, |file| crate::pyre::reading(&file.path, || f(file)))
    }
}

/// The mode git would list the file at `path` with.
fn disk_mode(path: &Path) -> String {
    let Ok(meta) = std::fs::symlink_metadata(path) else {
        return "100644".to_string();
    };
    if meta.file_type().is_symlink() {
        return "120000".to_string();
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        if meta.permissions().mode() & 0o111 != 0 {
            return "100755".to_string();
        }
    }
    "100644".to_string()
}

/// Whether `dir` is the top level of a checkout of its own: an uninitialised submodule is an
/// empty directory, which git reads as part of the superproject.
pub(crate) fn is_checkout_top(dir: &Path) -> bool {
    let Ok(top) = git_line(dir, &["rev-parse", "--show-toplevel"]) else {
        return false;
    };
    match (std::fs::canonicalize(dir), std::fs::canonicalize(&top)) {
        (Ok(dir), Ok(top)) => dir == top,
        _ => false,
    }
}

/// Whether one of `globs` matches `path`; each path is, where there are none to ask.
fn matches_any(globs: Option<&[Re]>, path: &str) -> bool {
    globs.is_none_or(|globs| globs.iter().any(|glob| glob.fullmatch(path).is_some()))
}

/// Paths ordered component by component, as Python orders `pathlib.Path`s: `a/b/c` before
/// `a/b-c`, which a plain string order reverses.
fn path_order(a: &str, b: &str) -> Ordering {
    a.split('/').cmp(b.split('/'))
}

/// The regular expression a declaration glob matches a whole path with (`git_tree.glob_regex`):
/// `**/` any directories, `**` anything, `*` and `?` within one component.
pub fn glob_regex(pattern: &str) -> std::result::Result<Re, String> {
    if pattern.is_empty()
        || pattern.starts_with('/')
        || pattern.contains('\\')
        || pattern.contains("//")
    {
        return Err(format!(
            "glob {}: a pattern is a non-empty path relative to the root",
            py::py_repr_str(pattern)
        ));
    }
    let chars: Vec<char> = pattern.chars().collect();
    let mut out = String::new();
    let mut i = 0;
    while i < chars.len() {
        if chars[i..].starts_with(&['*', '*', '/']) {
            out.push_str("(?:[^/]+/)*");
            i += 3;
        } else if chars[i..].starts_with(&['*', '*']) {
            out.push_str(".*");
            i += 2;
        } else if chars[i] == '*' {
            out.push_str("[^/]*");
            i += 1;
        } else if chars[i] == '?' {
            out.push_str("[^/]");
            i += 1;
        } else {
            out.push_str(&pyre::escape(&chars[i].to_string()));
            i += 1;
        }
    }
    Ok(Re::new(&out, pyre::NONE))
}

/// The NUL-separated entries of a `-z` listing.
pub(crate) fn entries(listing: &[u8]) -> impl Iterator<Item = String> + '_ {
    listing
        .split(|&b| b == 0)
        .filter(|entry| !entry.is_empty())
        .map(|entry| String::from_utf8_lossy(entry).into_owned())
}

#[cfg(test)]
mod tests {
    use super::{glob_regex, path_order, Corpus, Entry, ObjectId};
    use crate::scratch::Fixture;
    use crate::Literals;
    use std::cmp::Ordering;
    use std::collections::BTreeSet;
    use std::path::{Path, PathBuf};
    use std::process::Command;
    use std::sync::Arc;

    /// What `corpus` records of what `f` reads, as each read is named.
    fn traced(corpus: &Corpus, f: impl FnOnce(&Corpus)) -> Vec<String> {
        corpus.tracer().begin();
        f(corpus);
        corpus
            .tracer()
            .end()
            .iter()
            .map(ToString::to_string)
            .collect()
    }

    #[test]
    fn a_traced_run_records_each_path_listing_and_file_it_reads() {
        let corpus = Corpus::in_memory([("a/x.rs", "x"), ("b/c.toml", "c = 1"), ("c/d.rs", "d")]);
        // Red when a reader that names a path, or one that lists a directory, records nothing.
        let got = traced(&corpus, |c| {
            assert!(c.file("a/x.rs").is_some());
            assert!(c.file("absent").is_none());
            assert_eq!(c.under("a/"), ["a/x.rs"]);
            assert_eq!(c.glob("b/*.toml").unwrap(), ["b/c.toml"]);
            assert_eq!(c.rust_sources("c").len(), 1);
            assert!(c.oid("c/d.rs").unwrap().is_some());
        });
        assert_eq!(
            got,
            [
                "a/x.rs",
                "absent",
                "c/d.rs",
                "the names under a",
                "the names b/*.toml matches",
                "the names c/**/*.rs matches",
            ]
        );
        // Red when a file read from a listing is not recorded, or a listing of the whole tree is
        // not.
        let got = traced(&corpus, |c| {
            assert_eq!(c.files()[1].text().unwrap(), "c = 1");
            let _ = c.entries();
        });
        assert_eq!(got, ["b/c.toml", "the names of the whole tree"]);
    }

    #[test]
    fn a_reader_that_names_its_files_by_globs_lists_what_they_match() {
        let corpus = Corpus::in_memory([
            ("a/x.rs", ""),
            ("a/b/y.rs", ""),
            ("a/z.py", ""),
            ("ab/x", ""),
        ]);
        let got = traced(&corpus, |c| {
            let files = c.files_in(&["a/**/*.rs", "ab/*"]).map(|file| file.path());
            assert_eq!(files.collect::<Vec<_>>(), ["a/b/y.rs", "a/x.rs", "ab/x"]);
            let entries = c.entries_in(&["**/*.py"]).map(|(path, _)| path.as_str());
            assert_eq!(entries.collect::<Vec<_>>(), ["a/z.py"]);
            assert!(c.holds("ab/x") && !c.holds("ab"));
            assert!(c.holds_under("a/") && !c.holds_under("a/z.py") && !c.holds_under("b"));
        });
        assert_eq!(
            got,
            [
                "ab",
                "ab/x",
                "the names **/*.py matches",
                "the names a/**/*.rs matches",
                "the names ab/* matches",
                "whether a path is under a",
                "whether a path is under a/z.py",
                "whether a path is under b",
            ]
        );
        // Red when what is no glob reads fewer names than it says.
        let got = traced(&corpus, |c| assert_eq!(c.files_in(&["/a"]).count(), 4));
        assert_eq!(got, ["the names of the whole tree"]);
    }

    #[test]
    fn a_file_is_recorded_by_each_run_that_reads_it_and_by_nothing_else() {
        let corpus = Corpus::in_memory([("a.rs", "fn a() {}")]);
        let file = corpus.file("a.rs").unwrap();
        assert!(file.syntax().is_ok());
        // Red when a view computed before the run is answered without recording the read.
        let syntax = traced(&corpus, |_| {
            let _ = file.syntax();
        });
        assert_eq!(syntax, ["a.rs"]);
        let blob = traced(&corpus, |_| {
            let _ = file.blob_id();
        });
        assert_eq!(blob, ["a.rs"]);
        let name = traced(&corpus, |_| {
            let _ = file.path();
        });
        assert!(name.is_empty());
        assert!(corpus.tracer().end().is_empty());
    }

    #[test]
    fn where_the_tree_is_and_what_cargo_and_a_submodule_answer_are_recorded() {
        let corpus = Corpus::in_memory([("a.rs", "")]);
        let got = traced(&corpus, |c| {
            assert_eq!(c.root(), None);
            assert!(c.cargo_metadata("crates", &["--no-deps"]).is_err());
            assert!(c.submodule("vendor/x").unwrap().is_none());
        });
        assert_eq!(
            got,
            [
                "vendor/x",
                "the cargo graph of crates",
                crate::trace::LOCATION,
            ]
        );
        // Red when a gitlink's checkout, which its commit does not pin, is not recorded.
        let fx = Fixture::new();
        fx.commit(
            &[("a.txt", Some("a\n"))],
            &[("vendor/sub", Some(&"2".repeat(40)))],
        );
        // An uninitialised submodule is an empty directory in a checkout.
        std::fs::create_dir_all(fx.root().join("vendor/sub")).unwrap();
        let corpus = Corpus::work_tree(fx.root()).unwrap();
        let got = traced(&corpus, |c| {
            assert!(c.submodule("vendor/sub").unwrap().is_none());
        });
        assert_eq!(got, ["vendor/sub", "the checkout of vendor/sub"]);
    }

    #[test]
    fn a_traced_run_reads_again_what_test_only_files_held_from_before() {
        let corpus = Corpus::in_memory([
            ("crates/a/src/lib.rs", "#[cfg(test)]\nmod tests;\n"),
            ("crates/a/src/tests.rs", "fn t() {}\n"),
        ]);
        let before = corpus.test_only_files("crates/a").unwrap();
        assert_eq!(before.iter().collect::<Vec<_>>(), ["crates/a/src/tests.rs"]);
        // Red when the answer held from outside the run is handed back with nothing recorded.
        let got = traced(&corpus, |c| {
            assert_eq!(c.test_only_files("crates/a").unwrap(), before);
        });
        assert_eq!(
            got,
            [
                "crates/a/src/lib.rs",
                "crates/a/src/tests.rs",
                "the names crates/a/**/*.rs matches",
            ]
        );
    }

    /// Red when a graph is read twice of one tree, or a run it is handed to records other reads than
    /// the run that read it did; and when the run that read it loses what it read beside it.
    #[test]
    fn a_type_graph_is_read_once_and_each_run_records_what_it_was_read_from() {
        let corpus = Corpus::in_memory([
            ("crates/Cargo.toml", "[workspace]\n"),
            ("crates/a/Cargo.toml", "[package]\nname = \"a\"\n"),
            ("crates/a/src/lib.rs", "mod held;\n"),
            ("crates/a/src/held.rs", "pub struct Held { of: u8 }\n"),
            ("notes.txt", ""),
        ]);
        let crates = BTreeSet::from(["a".to_string()]);
        let mut graphs = Vec::new();
        let mut read = |beside: bool| {
            traced(&corpus, |c| {
                if beside {
                    c.text("notes.txt").unwrap();
                }
                graphs.push(c.type_graph(&crates).unwrap());
            })
        };
        let (mut first, second) = (read(true), read(false));
        assert!(second.contains(&"crates/a/src/held.rs".to_string()));
        let at = first.iter().position(|read| read == "notes.txt");
        first.remove(at.expect("what was read before the graph"));
        assert_eq!(first, second);
        assert!(Arc::ptr_eq(&graphs[0], &graphs[1]));
        assert_eq!(graphs[0].find("a::held::Held").len(), 1);
        let other = corpus.type_graph(&BTreeSet::new()).unwrap();
        assert!(!Arc::ptr_eq(&graphs[0], &other));
    }

    #[test]
    fn a_corpus_traced_by_another_tracer_records_every_read_there() {
        let tracer = crate::Tracer::default();
        let corpus = Corpus::in_memory([("a.rs", "a")]).traced(tracer.clone());
        let file = &corpus.files()[0];
        tracer.begin();
        assert_eq!(file.text().unwrap(), "a");
        let got: Vec<String> = tracer.end().iter().map(ToString::to_string).collect();
        assert_eq!(got, ["a.rs"]);
    }

    #[test]
    fn one_parse_reads_what_each_reader_of_a_file_s_items_reads() {
        let texts = [
            "mod a;\npub struct S { v: Vec<u8> }\n#[cfg(test)]\nmod tests { struct T { n: u8 } }\n",
            "#!/usr/bin/env run\npub struct S { v: u8 }\n",
            "#![cfg(test)]\npub struct S { v: u8 }\n",
            "let x = 1; struct S { v: u8 }\n",
            "struct {\n",
        ];
        for text in texts {
            let at_once = Corpus::in_memory([("a.rs", text)]);
            let apart = Corpus::in_memory([("a.rs", text)]);
            let (file, each) = (at_once.file("a.rs").unwrap(), apart.file("a.rs").unwrap());
            assert_eq!(file.read_items().is_ok(), text != "struct {\n", "{text}");
            assert_eq!(
                format!("{:?}", file.syntax()),
                format!("{:?}", each.syntax()),
                "{text}"
            );
            assert_eq!(
                format!("{:?}", file.shapes()),
                format!("{:?}", each.shapes()),
                "{text}"
            );
        }
    }

    #[test]
    fn paths_order_by_component() {
        assert_eq!(path_order("a/b/c", "a/b-c"), Ordering::Less);
        assert_eq!(path_order("a/b", "a/b/c"), Ordering::Less);
        let corpus = Corpus::in_memory([("a/b-c.rs", ""), ("a/b/c.rs", ""), ("a/a.rs", "")]);
        let paths: Vec<_> = corpus.files().iter().map(|f| f.path()).collect();
        assert_eq!(paths, ["a/a.rs", "a/b/c.rs", "a/b-c.rs"]);
    }

    #[test]
    fn a_blob_id_is_gits() {
        // `printf 'hello\n' | git hash-object --stdin`
        assert_eq!(
            ObjectId::of_blob(b"hello\n").to_string(),
            "ce013625030ba8dba906f756967f9e9ca394464a"
        );
        assert_eq!(
            ObjectId::from_hex("ce013625030ba8dba906f756967f9e9ca394464a"),
            Some(ObjectId::of_blob(b"hello\n"))
        );
    }

    #[test]
    fn rust_sources_are_the_rs_files_under_a_directory() {
        let corpus = Corpus::in_memory([
            ("crates/a/src/lib.rs", ""),
            ("crates/a/Cargo.toml", ""),
            ("cratesx/b.rs", ""),
            ("tools/c.rs", ""),
        ]);
        let paths: Vec<_> = corpus
            .rust_sources("crates")
            .iter()
            .map(|f| f.path())
            .collect();
        assert_eq!(paths, ["crates/a/src/lib.rs"]);
    }

    #[test]
    fn the_paths_under_a_directory_are_those_below_it_alone() {
        let names = ["a-b/x", "a.rs", "a/b/y", "a/z", "a0/x", "b"];
        let corpus = Corpus::in_memory(names.map(|n| (n, "")));
        // Red if a path below the directory is left out, or one whose name only starts with the
        // directory's, or sorts beside it, is taken.
        assert_eq!(corpus.under("a"), ["a/b/y", "a/z"]);
        assert_eq!(corpus.under("a/"), ["a/b/y", "a/z"]);
        assert_eq!(corpus.under("a/b"), ["a/b/y"]);
        assert!(corpus.under("a/z").is_empty() && corpus.under("c").is_empty());
        let mut sorted = names.to_vec();
        sorted.sort_unstable();
        assert_eq!(corpus.under(""), sorted);
    }

    #[test]
    fn every_view_of_a_file_is_one_value() {
        let corpus = Corpus::in_memory([("a.rs", "fn f() {} // x\n")]);
        let file = corpus.file("a.rs").unwrap();
        let first = file.stripped(Literals::Keep).unwrap();
        let second = file.stripped(Literals::Keep).unwrap();
        assert!(std::ptr::eq(first, second));
        assert!(std::ptr::eq(file.syntax().unwrap(), file.syntax().unwrap()));
        assert_eq!(file.line_of(5).unwrap(), 1);
    }

    #[test]
    fn par_map_keeps_the_order_it_was_given() {
        let names: Vec<String> = (0..100).map(|i| format!("f{i:03}.rs")).collect();
        let corpus = Corpus::in_memory(names.iter().map(|n| (n.clone(), n.clone())));
        let files: Vec<_> = corpus.files().iter().collect();
        let texts = corpus.par_map(&files, |f| f.text().unwrap().to_string());
        assert_eq!(texts, names);
    }

    /// A scratch repository under the system's temporary directory, removed on drop.
    struct Scratch(PathBuf);

    impl Scratch {
        fn new(name: &str) -> Self {
            let dir = std::env::temp_dir().join(format!("wz-corpus-{name}-{}", std::process::id()));
            let _ = std::fs::remove_dir_all(&dir);
            std::fs::create_dir_all(&dir).unwrap();
            let scratch = Scratch(dir);
            scratch.git(&["init", "-q"]);
            scratch.git(&["config", "user.email", "corpus@example.invalid"]);
            scratch.git(&["config", "user.name", "corpus"]);
            scratch
        }

        fn git(&self, args: &[&str]) {
            let status = Command::new("git")
                .arg("-C")
                .arg(&self.0)
                .args(args)
                .status()
                .unwrap();
            assert!(status.success(), "git {args:?}");
        }

        fn write(&self, path: &str, text: &str) {
            let path = self.0.join(path);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, text).unwrap();
        }

        fn root(&self) -> &Path {
            &self.0
        }
    }

    impl Drop for Scratch {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn a_work_tree_is_what_a_commit_of_it_carries() {
        let repo = Scratch::new("worktree");
        repo.write(".gitignore", "target/\n");
        repo.write("src/lib.rs", "fn a() {}\n");
        repo.write("src/gone.rs", "fn g() {}\n");
        repo.git(&["add", "."]);
        repo.git(&["-c", "commit.gpgsign=false", "commit", "-q", "-m", "one"]);
        repo.write("src/new.rs", "fn n() {}\n");
        repo.write("src/staged.rs", "fn s() {}\n");
        repo.git(&["add", "src/staged.rs"]);
        repo.write("src/staged.rs", "fn s2() {}\n");
        repo.write("target/debug/build.rs", "fn b() {}\n");
        repo.write("src/lib.rs", "fn changed() {}\n");
        std::fs::remove_file(repo.root().join("src/gone.rs")).unwrap();

        let corpus = Corpus::work_tree(repo.root()).unwrap();
        let paths: Vec<_> = corpus.files().iter().map(|f| f.path()).collect();
        // The untracked src/new.rs is no part of it; the staged addition is, as it is on disk.
        assert_eq!(paths, [".gitignore", "src/lib.rs", "src/staged.rs"]);
        assert!(!corpus.entries().contains_key("src/new.rs"));
        assert_eq!(corpus.text("src/staged.rs").unwrap(), Some("fn s2() {}\n"));
        let lib = corpus.file("src/lib.rs").unwrap();
        assert_eq!(lib.text().unwrap(), "fn changed() {}\n");
        assert_eq!(
            lib.blob_id().unwrap(),
            ObjectId::of_blob(b"fn changed() {}\n")
        );
    }

    #[test]
    fn a_commit_is_the_blobs_of_its_tree() {
        let repo = Scratch::new("commit");
        repo.write("src/lib.rs", "fn a() {}\n");
        repo.write("src/gone.rs", "fn g() {}\n");
        repo.git(&["add", "."]);
        repo.git(&["-c", "commit.gpgsign=false", "commit", "-q", "-m", "one"]);
        repo.write("src/lib.rs", "fn changed() {}\n");

        let corpus = Corpus::commit(repo.root(), "HEAD").unwrap();
        let paths: Vec<_> = corpus.files().iter().map(|f| f.path()).collect();
        assert_eq!(paths, ["src/gone.rs", "src/lib.rs"]);
        let lib = corpus.file("src/lib.rs").unwrap();
        assert_eq!(lib.text().unwrap(), "fn a() {}\n");
        assert_eq!(lib.blob_id().unwrap(), ObjectId::of_blob(b"fn a() {}\n"));
        assert_eq!(
            corpus.file("src/gone.rs").unwrap().text().unwrap(),
            "fn g() {}\n"
        );
    }

    #[test]
    fn a_tree_object_is_its_blobs_and_no_commit() {
        let fx = Fixture::new();
        fx.commit(
            &[
                ("a.txt", Some("a\n")),
                ("Cargo.toml", Some("[workspace]\n")),
            ],
            &[],
        );
        std::fs::write(fx.root().join("a.txt"), "staged\n").unwrap();
        crate::git::git(fx.root(), &["add", "a.txt"]).unwrap();
        let id = crate::git::git_line(fx.root(), &["write-tree"]).unwrap();
        std::fs::write(fx.root().join("a.txt"), "on disk\n").unwrap();
        std::fs::write(fx.root().join("Cargo.toml"), "[workspace]\nmembers = []\n").unwrap();
        let corpus = Corpus::tree(fx.root(), &id).unwrap();
        // Red when the disk is read, or the commit the index was staged on.
        assert_eq!(corpus.text("a.txt").unwrap(), Some("staged\n"));
        assert_eq!(corpus.tree_id(), Some(id.as_str()));
        assert_eq!(corpus.commit_id(), None);
        // Red when a tree object's corpus is taken for a work tree: cargo would read the manifest on disk.
        assert!(corpus.cargo_metadata("", &[]).is_err());
        assert!(Corpus::tree(fx.root(), "no-such-tree").is_err());
    }

    #[test]
    fn git_tree_selftest_cases() {
        let rx = glob_regex("docs/**/x?.md").unwrap();
        assert!(rx.fullmatch("docs/x1.md").is_some() && rx.fullmatch("docs/a/b/x2.md").is_some());
        assert!(rx.fullmatch("docs/x/.md").is_none());
        assert!(glob_regex("crates/*.toml")
            .unwrap()
            .fullmatch("crates/a/b.toml")
            .is_none());
        for bad in ["", "/abs", "a//b"] {
            assert!(glob_regex(bad).is_err(), "{bad:?} was accepted");
        }
        let fx = Fixture::new();
        let first = fx.commit(
            &[("a/one.txt", Some("1\n")), ("b.txt", Some("b\n"))],
            &[("vendor/sub", Some(&"1".repeat(40)))],
        );
        let second = fx.commit(&[("a/one.txt", Some("2\n")), ("b.txt", None)], &[]);
        let t1 = Corpus::commit(fx.root(), &first).unwrap();
        let t2 = Corpus::commit(fx.root(), &second).unwrap();
        assert_eq!(t1.text("a/one.txt").unwrap(), Some("1\n"));
        assert_eq!(t2.text("a/one.txt").unwrap(), Some("2\n"));
        assert_eq!(t1.text("a/one.txt").unwrap(), Some("1\n"));
        assert!(t1.entries().contains_key("b.txt") && !t2.entries().contains_key("b.txt"));
        assert_eq!(
            t1.entries()["vendor/sub"],
            Entry::Gitlink {
                commit: "1".repeat(40)
            }
        );
        assert_eq!(t1.entries()["vendor/sub"].mode(), "160000");
        assert_eq!(t1.oid("vendor/sub").unwrap(), Some("1".repeat(40)));
        assert_eq!(t1.read("vendor/sub").unwrap(), None);
        assert_eq!(t1.commit_id(), Some(first.as_str()));
        assert_eq!(t1.glob("a/**").unwrap(), vec!["a/one.txt".to_string()]);
        assert!(Corpus::commit(fx.root(), "no-such-rev").is_err());
    }

    #[test]
    fn a_work_tree_lists_its_gitlinks_and_the_mode_of_a_staged_file() {
        let fx = Fixture::new();
        fx.commit(
            &[("a.txt", Some("a\n"))],
            &[("vendor/sub", Some(&"2".repeat(40)))],
        );
        // An uninitialised submodule is an empty directory in a checkout.
        std::fs::create_dir_all(fx.root().join("vendor/sub")).unwrap();
        std::fs::write(fx.root().join("new.sh"), "#!/bin/sh\n").unwrap();
        std::fs::write(fx.root().join("untracked.txt"), "u\n").unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let path = fx.root().join("new.sh");
            std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
        }
        crate::git::git(fx.root(), &["add", "new.sh"]).unwrap();
        let corpus = Corpus::work_tree(fx.root()).unwrap();
        let listed: Vec<_> = corpus.entries().keys().map(String::as_str).collect();
        assert_eq!(listed, ["a.txt", "new.sh", "vendor/sub"]);
        assert_eq!(corpus.gitlinks()["vendor/sub"], "2".repeat(40));
        assert_eq!(corpus.entries()["a.txt"].mode(), "100644");
        #[cfg(unix)]
        assert_eq!(corpus.entries()["new.sh"].mode(), "100755");
        assert_eq!(
            corpus.oid("a.txt").unwrap(),
            Some(ObjectId::of_blob(b"a\n").to_string())
        );
        assert!(corpus.file("vendor/sub").is_none());
        assert_eq!(corpus.commit_id(), None);
    }

    /// A repository of its own at `dir`, with one commit of `files`.
    fn nested_repo(dir: &Path, files: &[(&str, &str)]) -> String {
        std::fs::create_dir_all(dir).unwrap();
        crate::git::git(dir, &["init", "-q"]).unwrap();
        for (path, text) in files {
            let target = dir.join(path);
            std::fs::create_dir_all(target.parent().unwrap()).unwrap();
            std::fs::write(target, text).unwrap();
        }
        crate::git::git(dir, &["add", "."]).unwrap();
        crate::git::git(
            dir,
            &[
                "-c",
                "user.name=fixture",
                "-c",
                "user.email=fixture@invalid",
                "-c",
                "commit.gpgsign=false",
                "-c",
                "core.hooksPath=/dev/null",
                "commit",
                "-q",
                "-m",
                "sub",
            ],
        )
        .unwrap();
        crate::git::git_line(dir, &["rev-parse", "HEAD"]).unwrap()
    }

    #[test]
    fn a_submodule_is_its_own_head_and_none_when_not_checked_out() {
        let fx = Fixture::new();
        let head = nested_repo(
            &fx.root().join("vendor/sub"),
            &[("include/a.h", "int a;\n"), ("README", "sub\n")],
        );
        fx.commit(
            &[("top.txt", Some("t\n"))],
            &[
                ("vendor/sub", Some(&head)),
                ("vendor/absent", Some(&"3".repeat(40))),
            ],
        );
        // Not checked out: an empty directory, as a checkout leaves an uninitialised submodule.
        std::fs::create_dir_all(fx.root().join("vendor/absent")).unwrap();
        // What the submodule's HEAD does not carry is no part of it.
        std::fs::write(fx.root().join("vendor/sub/include/a.h"), "int edited;\n").unwrap();
        std::fs::write(fx.root().join("vendor/sub/untracked.h"), "u\n").unwrap();

        let corpus = Corpus::work_tree(fx.root()).unwrap();
        let sub = corpus
            .submodule("vendor/sub")
            .unwrap()
            .expect("checked out");
        let paths: Vec<_> = sub.files().iter().map(|f| f.path()).collect();
        assert_eq!(paths, ["README", "include/a.h"]);
        assert_eq!(sub.text("include/a.h").unwrap(), Some("int a;\n"));
        assert_eq!(sub.commit_id(), Some(head.as_str()));
        assert!(std::sync::Arc::ptr_eq(
            &sub,
            &corpus.submodule("vendor/sub").unwrap().unwrap()
        ));
        assert!(corpus.submodule("vendor/absent").unwrap().is_none());
        assert!(corpus.submodule("vendor/gone").unwrap().is_none());
        assert!(corpus.submodule("top.txt").unwrap().is_none());
        let commit = Corpus::commit(fx.root(), "HEAD").unwrap();
        let from_commit = commit
            .submodule("vendor/sub")
            .unwrap()
            .expect("checked out");
        assert_eq!(from_commit.text("include/a.h").unwrap(), Some("int a;\n"));
        assert!(Corpus::in_memory([("a", "")])
            .submodule("a")
            .unwrap()
            .is_none());
    }

    #[test]
    fn an_external_directory_is_every_file_a_walk_finds_and_is_read_once() {
        let dir = crate::scratch::TempDir::new("wz-external-").unwrap();
        let root = dir.path.clone();
        std::fs::create_dir_all(root.join("src/deep")).unwrap();
        std::fs::write(root.join("a.txt"), "a\n").unwrap();
        std::fs::write(root.join("src/deep/b.rs"), "fn b() {}\n").unwrap();
        std::fs::write(root.join("src/b-c.rs"), "").unwrap();
        // A repository nested in the walked tree: its files are walked, its .git is not.
        nested_repo(&root.join("nested"), &[("n.txt", "n\n")]);
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::write(root.join("run.sh"), "#!/bin/sh\n").unwrap();
            let exec = std::fs::Permissions::from_mode(0o755);
            std::fs::set_permissions(root.join("run.sh"), exec).unwrap();
            std::os::unix::fs::symlink(root.join("a.txt"), root.join("link.txt")).unwrap();
            std::os::unix::fs::symlink(root.join("src"), root.join("src-link")).unwrap();
        }

        let corpus = Corpus::external(&root).unwrap();
        let listed: Vec<_> = corpus.entries().keys().map(String::as_str).collect();
        #[cfg(unix)]
        assert_eq!(
            listed,
            [
                "a.txt",
                "link.txt",
                "nested/n.txt",
                "run.sh",
                "src/b-c.rs",
                "src/deep/b.rs"
            ]
        );
        #[cfg(not(unix))]
        assert_eq!(
            listed,
            ["a.txt", "nested/n.txt", "src/b-c.rs", "src/deep/b.rs"]
        );
        assert_eq!(corpus.text("src/deep/b.rs").unwrap(), Some("fn b() {}\n"));
        assert_eq!(corpus.entries()["a.txt"].mode(), "100644");
        #[cfg(unix)]
        {
            assert_eq!(corpus.entries()["run.sh"].mode(), "100755");
            assert_eq!(corpus.entries()["link.txt"].mode(), "120000");
            assert_eq!(corpus.text("link.txt").unwrap(), Some("a\n"));
        }
        assert!(std::sync::Arc::ptr_eq(
            &corpus,
            &Corpus::external(&root).unwrap()
        ));
        assert!(Corpus::external(&root.join("absent")).is_err());
    }

    #[test]
    fn an_external_checkout_is_read_as_a_work_tree() {
        let fx = Fixture::new();
        fx.commit(&[("src/lib.rs", Some("fn a() {}\n"))], &[]);
        std::fs::write(fx.root().join("untracked.rs"), "fn u() {}\n").unwrap();
        let corpus = Corpus::external(fx.root()).unwrap();
        let listed: Vec<_> = corpus.entries().keys().map(String::as_str).collect();
        assert_eq!(listed, ["src/lib.rs"]);
        assert_eq!(corpus.commit_id(), None);
        // A directory inside a checkout is no checkout of its own: it is walked.
        let below = Corpus::external(&fx.root().join("src")).unwrap();
        let listed: Vec<_> = below.entries().keys().map(String::as_str).collect();
        assert_eq!(listed, ["lib.rs"]);
    }

    #[test]
    fn toml_and_json_keep_the_order_the_file_states_and_are_read_once() {
        let corpus = Corpus::in_memory([
            ("a.toml", "z = 1\na = 2\n[t]\ny = \"x\"\nb = [1, 2]\n"),
            (
                "b.json",
                "{\"z\": 1, \"a\": {\"y\": 2, \"b\": 3}, \"z\": 4}",
            ),
            ("bad.toml", "a = \n"),
        ]);
        let table = corpus.toml("a.toml").unwrap().unwrap();
        assert_eq!(table.keys().collect::<Vec<_>>(), ["z", "a", "t"]);
        let inner = table["t"].as_table().unwrap();
        assert_eq!(inner.keys().collect::<Vec<_>>(), ["y", "b"]);
        assert!(std::ptr::eq(table, corpus.toml("a.toml").unwrap().unwrap()));
        let value = corpus.json("b.json").unwrap().unwrap();
        let keys: Vec<_> = value.as_object().unwrap().keys().collect();
        assert_eq!(keys, ["z", "a"]);
        assert_eq!(value["z"], 4);
        let inner: Vec<_> = value["a"].as_object().unwrap().keys().collect();
        assert_eq!(inner, ["y", "b"]);
        assert!(corpus.toml("bad.toml").is_err());
        assert_eq!(corpus.toml("absent.toml").unwrap(), None);
    }

    #[test]
    fn json_reads_the_bytes_as_json_loads_and_sha256_is_hashlibs() {
        let corpus = Corpus::in_memory([
            ("bom.json", "\u{feff}{\"k\": 12345678901234567890123}"),
            ("abc.txt", "abc"),
            ("nan.json", "[NaN]"),
        ]);
        let value = corpus.json("bom.json").unwrap().unwrap();
        assert_eq!(value["k"].to_string(), "12345678901234567890123");
        let refused = corpus.json("nan.json").unwrap_err().to_string();
        assert!(refused.starts_with("nan.json: is not JSON: "), "{refused}");
        let digest = corpus.sha256("abc.txt").unwrap().unwrap();
        assert_eq!(
            digest,
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
        assert!(std::ptr::eq(
            digest,
            corpus.sha256("abc.txt").unwrap().unwrap()
        ));
        assert_eq!(corpus.sha256("absent.txt").unwrap(), None);
    }

    #[test]
    fn cargo_metadata_runs_once_per_directory_and_arguments() {
        let fx = Fixture::new();
        fx.commit(
            &[
                (
                    "w/Cargo.toml",
                    Some("[package]\nname = \"probe\"\nversion = \"0.1.0\"\nedition = \"2021\"\n\n[workspace]\n"),
                ),
                ("w/src/lib.rs", Some("")),
            ],
            &[],
        );
        let corpus = Corpus::work_tree(fx.root()).unwrap();
        let args = ["--no-deps", "--format-version", "1", "--offline"];
        let first = corpus.cargo_metadata("w", &args).unwrap();
        assert_eq!(first.code, Some(0), "{}", first.stderr);
        let names: Vec<_> = first.json().unwrap()["packages"]
            .as_array()
            .unwrap()
            .iter()
            .map(|p| p["name"].as_str().unwrap())
            .collect();
        assert_eq!(names, ["probe"]);
        assert!(std::sync::Arc::ptr_eq(
            &first,
            &corpus.cargo_metadata("w", &args).unwrap()
        ));
        let other = corpus
            .cargo_metadata("w", &["--no-deps", "--format-version=1", "--offline"])
            .unwrap();
        assert!(!std::sync::Arc::ptr_eq(&first, &other));
        let refused = corpus.cargo_metadata("absent", &args).unwrap_err();
        assert!(
            refused.to_string().contains("cargo metadata in"),
            "{refused}"
        );
        // Red when a commit whose files cargo reads are the work tree's is not answered there.
        let commit = Corpus::commit(fx.root(), "HEAD").unwrap();
        assert_eq!(
            commit.cargo_metadata("w", &args).unwrap().stdout,
            first.stdout
        );
        assert!(Corpus::in_memory([("a", "")])
            .cargo_metadata("", &args)
            .is_err());
    }

    #[test]
    fn cargo_tree_runs_once_per_directory_and_arguments_apart_from_metadata() {
        let fx = Fixture::new();
        fx.commit(
            &[
                (
                    "w/Cargo.toml",
                    Some("[package]\nname = \"probe\"\nversion = \"0.1.0\"\nedition = \"2021\"\n\n[workspace]\n"),
                ),
                ("w/src/lib.rs", Some("")),
            ],
            &[],
        );
        let corpus = Corpus::work_tree(fx.root()).unwrap();
        let args = ["--offline", "--prefix", "none"];
        let first = corpus.cargo_tree("w", &args).unwrap();
        assert_eq!(first.code, Some(0), "{}", first.stderr);
        assert!(
            first.stdout.starts_with("probe v0.1.0 ("),
            "{}",
            first.stdout
        );
        assert!(std::sync::Arc::ptr_eq(
            &first,
            &corpus.cargo_tree("w", &args).unwrap()
        ));
        let metadata = corpus.cargo_metadata("w", &args).unwrap();
        assert!(!std::sync::Arc::ptr_eq(&first, &metadata));
        assert_ne!(metadata.code, Some(0));
        let refused = corpus.cargo_tree("absent", &args).unwrap_err();
        assert!(refused.to_string().contains("cargo tree in"), "{refused}");
        let none = Corpus::in_memory([("w/Cargo.toml", "")])
            .cargo_tree("w", &args)
            .unwrap_err();
        assert!(
            none.to_string().starts_with("cargo tree reads a work tree"),
            "{none}"
        );
    }

    const PROBE: &str =
        "[package]\nname = \"probe\"\nversion = \"0.1.0\"\nedition = \"2021\"\n\n[workspace]\n";
    const TREE_ARGS: [&str; 3] = ["--offline", "--prefix", "none"];

    /// A repository whose `w` is one package cargo lists offline, its lock file the one cargo
    /// writes, so no run of cargo rewrites it; and the commit that holds it.
    fn probe() -> (Fixture, String) {
        let fx = Fixture::new();
        fx.commit(
            &[
                (".gitignore", Some("target/\n")),
                ("w/Cargo.toml", Some(PROBE)),
                ("w/src/lib.rs", Some("")),
            ],
            &[],
        );
        let made = Command::new("cargo")
            .args(["generate-lockfile", "--offline"])
            .current_dir(fx.root().join("w"))
            .output()
            .unwrap();
        assert!(made.status.success(), "{made:?}");
        let lock = std::fs::read_to_string(fx.root().join("w/Cargo.lock")).unwrap();
        let head = fx.commit(&[("w/Cargo.lock", Some(&lock))], &[]);
        (fx, head)
    }

    /// What `cargo tree` of `w` in the corpus of `id` refuses with.
    fn refused(fx: &Fixture, id: &str) -> String {
        Corpus::tree(fx.root(), id)
            .unwrap()
            .cargo_tree("w", &TREE_ARGS)
            .unwrap_err()
            .to_string()
    }

    #[test]
    fn cargo_read_names_each_file_cargo_reads_and_git_lists_them_all() {
        use super::{cargo_pathspecs, cargo_read, CargoRead};
        use crate::git::git;
        let read = [
            "Cargo.toml",
            "w/Cargo.lock",
            "w/rust-toolchain",
            "rust-toolchain.toml",
            ".cargo/config",
            "w/.cargo/config.toml",
        ];
        let found = [
            "w/build.rs",
            "w/src/lib.rs",
            "w/src/main.rs",
            "w/src/bin/run.rs",
            "w/src/bin/run/main.rs",
        ];
        let listed = [
            "w/tests/t.rs",
            "w/tests/t/main.rs",
            "w/examples/e.rs",
            "w/benches/b/main.rs",
        ];
        let none = [
            "w/src/a.rs",
            "w/src/bin/run/util.rs",
            "w/tests/t/util.rs",
            "w/config.toml",
            "docs/Cargo.toml.md",
        ];
        for path in read {
            assert_eq!(cargo_read("tree", path), Some(CargoRead::Bytes), "{path}");
        }
        for path in found {
            assert_eq!(
                cargo_read("tree", path),
                Some(CargoRead::Presence),
                "{path}"
            );
        }
        // Red when a target only metadata lists is held against a run of tree.
        for path in listed {
            assert_eq!(cargo_read("tree", path), None, "{path}");
            assert_eq!(
                cargo_read("metadata", path),
                Some(CargoRead::Presence),
                "{path}"
            );
        }
        for path in none {
            assert_eq!(cargo_read("metadata", path), None, "{path}");
        }
        // Red when a pathspec git narrows its listing by leaves out a file cargo reads.
        let fx = Fixture::new();
        let all: Vec<&str> = read.iter().chain(&found).chain(&listed).copied().collect();
        let files: Vec<(&str, Option<&str>)> = all.iter().map(|&path| (path, Some(""))).collect();
        fx.commit(&files, &[]);
        let specs = cargo_pathspecs("metadata");
        let mut args = vec!["ls-files", "-z", "--"];
        args.extend(specs.iter().map(String::as_str));
        let mut seen: Vec<String> = super::entries(&git(fx.root(), &args).unwrap()).collect();
        seen.sort();
        let mut want: Vec<String> = all.iter().map(|path| path.to_string()).collect();
        want.sort();
        assert_eq!(seen, want);
    }

    #[test]
    fn cargo_answers_a_tree_whose_files_cargo_reads_are_the_work_trees() {
        let (fx, head) = probe();
        // Sources apart from the targets' presence, an untracked file cargo does not read, and an
        // ignored manifest are no part of what cargo answers.
        std::fs::write(fx.root().join("w/src/lib.rs"), "pub fn edited() {}\n").unwrap();
        std::fs::write(fx.root().join("w/src/extra.rs"), "").unwrap();
        std::fs::create_dir_all(fx.root().join("target/x")).unwrap();
        std::fs::write(fx.root().join("target/x/Cargo.toml"), "[package]\n").unwrap();
        let tree = Corpus::tree(fx.root(), &head).unwrap();
        // Red when a corpus of a tree object is refused whatever its files.
        let run = tree.cargo_tree("w", &TREE_ARGS).unwrap();
        assert_eq!(run.code, Some(0), "{}", run.stderr);
        assert!(run.stdout.starts_with("probe v0.1.0 ("), "{}", run.stdout);
        let commit = Corpus::commit(fx.root(), &head).unwrap();
        assert_eq!(
            commit.cargo_tree("w", &TREE_ARGS).unwrap().stdout,
            run.stdout
        );
    }

    #[test]
    fn cargo_refuses_a_tree_whose_manifest_the_work_tree_does_not_hold() {
        let (fx, head) = probe();
        let manifest = fx.root().join("w/Cargo.toml");
        std::fs::write(&manifest, PROBE.replace("0.1.0", "0.2.0")).unwrap();
        let said = refused(&fx, &head);
        // Red when the work tree's manifest answers for the one the tree holds.
        assert!(
            said.starts_with(&format!(
                "cargo tree runs in the work tree at {}, which is not tree ",
                fx.root().display()
            )),
            "{said}"
        );
        assert!(
            said.ends_with("reads: w/Cargo.toml in the work tree is not the blob the tree holds"),
            "{said}"
        );
        // A parent whose manifest the commit after it changed is no tree the work tree holds.
        let next = fx.commit(
            &[("w/Cargo.toml", Some(&PROBE.replace("0.1.0", "0.2.0")))],
            &[],
        );
        assert!(refused(&fx, &head).contains("w/Cargo.toml in the work tree"));
        // A manifest the tree does not have, and the first path in their order named.
        std::fs::create_dir_all(fx.root().join("v")).unwrap();
        std::fs::write(fx.root().join("v/Cargo.toml"), "[package]\n").unwrap();
        let said = refused(&fx, &next);
        assert!(
            said.ends_with("reads: v/Cargo.toml is in the work tree and not in the tree"),
            "{said}"
        );
        assert!(
            refused(&fx, &head).ends_with(" not in the tree (1 more path(s) part)"),
            "{}",
            refused(&fx, &head)
        );
    }

    #[test]
    fn cargo_refuses_a_tree_whose_targets_the_work_tree_does_not_have() {
        let (fx, head) = probe();
        std::fs::remove_file(fx.root().join("w/src/lib.rs")).unwrap();
        let said = refused(&fx, &head);
        // Red when a target is judged by its bytes or not at all.
        assert!(
            said.ends_with("reads: w/src/lib.rs is in the tree and not in the work tree"),
            "{said}"
        );
        let (fx, head) = probe();
        std::fs::write(fx.root().join("w/src/main.rs"), "fn main() {}\n").unwrap();
        let said = refused(&fx, &head);
        assert!(
            said.ends_with("reads: w/src/main.rs is in the work tree and not in the tree"),
            "{said}"
        );
        // A test only metadata lists: tree is answered, metadata refused.
        let (fx, head) = probe();
        std::fs::create_dir_all(fx.root().join("w/tests")).unwrap();
        std::fs::write(fx.root().join("w/tests/t.rs"), "").unwrap();
        let tree = Corpus::tree(fx.root(), &head).unwrap();
        assert_eq!(tree.cargo_tree("w", &TREE_ARGS).unwrap().code, Some(0));
        let said = tree
            .cargo_metadata("w", &["--no-deps", "--format-version", "1", "--offline"])
            .unwrap_err()
            .to_string();
        assert!(
            said.ends_with("reads: w/tests/t.rs is in the work tree and not in the tree"),
            "{said}"
        );
    }
}

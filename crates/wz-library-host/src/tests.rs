// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

use std::cell::RefCell;
use std::fmt::Write as _;

use tracing::field::{Field, Visit};
use tracing::{span, Event, Level, Metadata, Subscriber};
use wz_library_abi::{ERR, LOG_INFO};

use super::*;

/// The table of a kind of library made for these tests, which has the two calls every kind has.
#[repr(C)]
#[derive(Clone, Copy)]
struct Kind {
    name: Text,
    begin: Option<Begin>,
    end: Option<End>,
}

// SAFETY: `repr(C)`, a `Text` and two `Option`s of function pointers, the first shape being all three.
unsafe impl Table for Kind {
    const MAJOR: u32 = 1;
    const MINOR: u32 = 0;
    const FIRST_SIZE: u32 = size_of::<Self>() as u32;

    fn begin(&self) -> Option<Begin> {
        self.begin
    }

    fn end(&self) -> Option<End> {
        self.end
    }

    unsafe fn missing(&self) -> Option<&'static str> {
        [
            // SAFETY: the texts of these tables are `static`.
            ("name", unsafe { self.name.as_str() }.is_none()),
            ("begin", self.begin.is_none()),
            ("end", self.end.is_none()),
        ]
        .into_iter()
        .find_map(|(field, missing)| missing.then_some(field))
    }
}

thread_local! {
    /// What the calls of the library below did on this thread, one line for each.
    static DONE: RefCell<Vec<String>> = const { RefCell::new(Vec::new()) };
}

fn done(what: String) {
    DONE.with_borrow_mut(|done| done.push(what));
}

fn taken() -> Vec<String> {
    DONE.take()
}

/// What an instance of the library below keeps: the host's table, and what it was begun with.
struct Kept {
    host: *const HostTable,
    config: String,
}

/// Writes one line to the host's log.
///
/// # Safety
/// `host` is a table that stands.
unsafe fn tell(host: *const HostTable, level: u32, line: &str) {
    // SAFETY: the caller's contract.
    unsafe {
        let host = read_sized(host, (&raw const (*host).size).read());
        let log = host.log.expect("every host has a log");
        log(host.ctx, level, Text::lend(line));
    }
}

/// Refuses a configuration that begins with "refuse", saying each of its other words as a reason.
unsafe extern "C" fn begin(
    host: *const HostTable,
    config: Text,
    why: Sink<Line>,
    out: *mut Instance,
) -> c_int {
    // SAFETY: the values of one call, as the ABI lends them.
    unsafe {
        let config = config.as_str().unwrap_or("(none)");
        tell(host, LOG_INFO, "asked to begin");
        if let Some(reasons) = config.strip_prefix("refuse") {
            for reason in reasons.split_whitespace() {
                let line = Line {
                    size: size_of::<Line>() as u32,
                    key: Text::NONE,
                    value: Text::lend(reason),
                };
                assert_eq!((why.say)(why.ctx, &line), OK);
            }
            return 7;
        }
        done(format!("begun with {config}"));
        let config = config.to_owned();
        out.write(Box::into_raw(Box::new(Kept { host, config })).cast());
    }
    OK
}

unsafe extern "C" fn end(instance: Instance) {
    // SAFETY: made of a `Box` by `begin`, whose table stands until this returns.
    unsafe {
        let kept = Box::from_raw(instance.cast::<Kept>());
        tell(kept.host, LOG_WARN, "ending");
        done(format!("ended {}", kept.config));
    }
}

static TABLE: Kind = Kind {
    name: Text::from_static("kind"),
    begin: Some(begin),
    end: Some(end),
};
static ENTRY: Entry<Kind> = Entry::new(&TABLE);

/// The library whose entry function answers `entry`. This program stands for the loaded file.
fn judged(entry: *const Entry<Kind>) -> Result<Opened<Kind>, OpenError> {
    keep_the_log();
    let this = libloading::os::unix::Library::this();
    // SAFETY: null, or an entry of a test that outlives the library's use.
    unsafe { Opened::judged(entry, this.into(), PathBuf::from("libkind.so")) }
}

thread_local! {
    /// What the host logged on this thread.
    static LOGGED: RefCell<Vec<(Level, String)>> = const { RefCell::new(Vec::new()) };
}

fn logged() -> Vec<(Level, String)> {
    LOGGED.take()
}

/// Has every line the host logs kept by the thread it is logged on.
///
/// A callsite keeps the answer of the subscriber it is first met under, so one set for a thread can
/// miss a line another thread met under none. Every test that reaches the host's log calls this
/// before, by [`judged`] or [`host`], so each callsite is met under the program's one. What an
/// earlier test logged on this thread is let go.
fn keep_the_log() {
    static KEPT: std::sync::Once = std::sync::Once::new();
    KEPT.call_once(|| {
        tracing::subscriber::set_global_default(Keeping).expect("this program sets no other")
    });
    LOGGED.take();
}

/// The host's table of an instance named `name`.
fn host(name: &str) -> Host {
    keep_the_log();
    Host::of(name)
}

/// The program's subscriber, which writes to [`LOGGED`].
struct Keeping;

struct Message(String);

impl Visit for Message {
    fn record_debug(&mut self, field: &Field, value: &dyn fmt::Debug) {
        if field.name() == "message" {
            write!(self.0, "{value:?}").unwrap();
        }
    }
}

impl Subscriber for Keeping {
    fn enabled(&self, _: &Metadata<'_>) -> bool {
        true
    }
    fn new_span(&self, _: &span::Attributes<'_>) -> span::Id {
        span::Id::from_u64(1)
    }
    fn record(&self, _: &span::Id, _: &span::Record<'_>) {}
    fn record_follows_from(&self, _: &span::Id, _: &span::Id) {}
    fn event(&self, event: &Event<'_>) {
        let mut message = Message(String::new());
        event.record(&mut message);
        let line = (*event.metadata().level(), message.0);
        LOGGED.with_borrow_mut(|logged| logged.push(line));
    }
    fn enter(&self, _: &span::Id) {}
    fn exit(&self, _: &span::Id) {}
}

/// An instance is ended once, when what holds it is dropped, and the host's table it was handed
/// stands until then.
///
/// Turned red by an end that does not run or runs twice, or by a host's table let go before it.
#[test]
fn an_instance_is_ended_once_when_it_is_dropped() {
    let opened = judged(&ENTRY).unwrap();
    let first = opened.begin("one", Some("a")).unwrap();
    let second = opened.begin("two", None).unwrap();
    assert_eq!(taken(), ["begun with a", "begun with (none)"]);
    drop(opened);
    drop(first);
    assert_eq!(taken(), ["ended a"]);
    assert_eq!(second.opened().path(), Path::new("libkind.so"));
    assert!(!second.instance().is_null());
    drop(second);
    assert_eq!(taken(), ["ended (none)"]);
    let info = |name: &str| (Level::INFO, format!("`{name}`: asked to begin"));
    let warn = |name: &str| (Level::WARN, format!("`{name}`: ending"));
    assert_eq!(
        logged(),
        [info("one"), info("two"), warn("one"), warn("two")]
    );
}

/// A refusal carries every reason the library said, or its number where it said none; there is no
/// instance to end, and what it logged is kept.
///
/// Turned red by a refusal that drops the reason, or by an end of what never began.
#[test]
fn a_refusal_carries_the_librarys_reasons_and_ends_nothing() {
    let opened = judged(&ENTRY).unwrap();
    let refused = |config| opened.begin("one", Some(config)).unwrap_err().reason;
    assert_eq!(refused("refuse full closed"), "full; closed");
    assert_eq!(refused("refuse"), "it gave no reason (code 7)");
    assert!(taken().is_empty());
    assert_eq!(logged().len(), 2);
}

/// An instance the library left null is one as any other.
///
/// Turned red by a host that takes null for no instance and does not end it.
#[test]
fn a_null_instance_is_ended_as_any_other_is() {
    unsafe extern "C" fn begin_null(
        _host: *const HostTable,
        _config: Text,
        _why: Sink<Line>,
        _out: *mut Instance,
    ) -> c_int {
        OK
    }
    unsafe extern "C" fn end_null(instance: Instance) {
        assert!(instance.is_null());
        done(String::from("ended"));
    }
    let table = Kind {
        begin: Some(begin_null),
        end: Some(end_null),
        ..TABLE
    };
    let running = judged(&Entry::new(&table))
        .unwrap()
        .begin("one", None)
        .unwrap();
    assert!(running.instance().is_null());
    assert!(taken().is_empty());
    drop(running);
    assert_eq!(taken(), ["ended"]);
}

/// Turned red by a configuration cut at the NUL inside it, or refused for it.
#[test]
fn a_configuration_with_a_nul_inside_arrives_whole() {
    let opened = judged(&ENTRY).unwrap();
    drop(opened.begin("one", Some("a\0b")).unwrap());
    assert_eq!(taken(), ["begun with a\0b", "ended a\0b"]);
}

/// The refusals of an entry, each telling the file and what is wrong with it.
///
/// Turned red by a table looked at before the gate passed: those of the first two are nobody's.
#[test]
fn a_library_that_does_not_fit_is_refused_before_its_table_is_read() {
    let told = |entry: *const Entry<Kind>| judged(entry).unwrap_err().to_string();
    let small = Entry::<Kind> {
        table_size: 20,
        ..Entry::new(ptr::without_provenance(1))
    };
    let first = size_of::<Kind>();
    assert_eq!(
        told(&small),
        format!(
            "libkind.so does not fit this host: its table has 20 bytes, and the ABI's first has \
             {first}"
        )
    );
    let later = Entry::<Kind> {
        abi_major: 2,
        ..Entry::new(ptr::without_provenance(1))
    };
    assert_eq!(
        told(&later),
        "libkind.so does not fit this host: it was built for ABI 2, and the host has 1"
    );
    assert_eq!(
        told(ptr::null()),
        "libkind.so's entry function answered null"
    );
    assert_eq!(
        told(&Entry::new(ptr::null())),
        "libkind.so's entry carries a null table"
    );
    let unnamed = Kind {
        name: Text::NONE,
        ..TABLE
    };
    assert_eq!(
        told(&Entry::new(&unnamed)),
        "libkind.so states no usable `name`"
    );
    let endless = Kind { end: None, ..TABLE };
    assert_eq!(
        told(&Entry::new(&endless)),
        "libkind.so states no usable `end`"
    );
}

/// Turned red by a level the host reads as another, or by one it does not know and drops.
#[test]
fn a_level_the_host_does_not_know_is_an_info() {
    let host = host("one");
    for level in 0..=6 {
        // SAFETY: the host's table stands until `host` is dropped.
        unsafe { tell(host.table(), level, "line") };
    }
    let levels: Vec<Level> = logged().into_iter().map(|(level, _)| level).collect();
    assert_eq!(
        levels,
        [
            Level::INFO,
            Level::ERROR,
            Level::WARN,
            Level::INFO,
            Level::DEBUG,
            Level::TRACE,
            Level::INFO
        ]
    );
}

/// A library may log from threads of its own while its instance runs, two at once.
///
/// Turned red by a line told under another name or lost.
#[test]
fn a_line_of_the_librarys_own_thread_is_told_under_its_name() {
    struct Lent(*const HostTable);
    // SAFETY: the ABI lets the host's log be called from any thread while the table stands.
    unsafe impl Sync for Lent {}
    impl Lent {
        fn table(&self) -> *const HostTable {
            self.0
        }
    }
    let host = Host::of("one");
    let lent = Lent(host.table());
    std::thread::scope(|threads| {
        for _ in 0..2 {
            threads.spawn(|| {
                with_lines(|lines| {
                    // SAFETY: `host` is dropped after the threads ended.
                    unsafe { tell(lent.table(), LOG_WARN, "line") };
                    assert_eq!(lines.taken(), [(Level::WARN, String::from("`one`: line"))]);
                });
            });
        }
    });
}

/// Turned red by a file that did not load told as one that did, or by a refusal that does not name
/// the file or the symbol.
#[test]
#[cfg_attr(
    miri,
    ignore = "the test hands a library to the host's dynamic loader, which the interpreter does \
              not have"
)]
fn a_file_with_no_entry_is_told_by_its_path_and_symbol() {
    let absent = Opened::<Kind>::open("/nonexistent/libkind.so", b"wz_kind_entry\0").unwrap_err();
    assert!(matches!(absent, OpenError::Load { .. }));
    assert!(absent.to_string().starts_with("/nonexistent/libkind.so "));
    let this = libloading::os::unix::Library::this();
    let path = PathBuf::from("this program");
    let entryless =
        Opened::<Kind>::from_library(this.into(), path, b"wz_kind_entry\0").unwrap_err();
    assert!(matches!(entryless, OpenError::NoEntry { .. }));
    assert!(entryless
        .to_string()
        .starts_with("this program exports no `wz_kind_entry`: "));
}

/// Turned red by an answer that is not `OK` read as one.
#[test]
fn every_answer_but_ok_refuses() {
    assert_eq!(Refused::unless_ok(|_| OK), Ok(()));
    let refused = Refused::unless_ok(|_| ERR).unwrap_err();
    assert_eq!(refused.reason, "it gave no reason (code -1)");
}

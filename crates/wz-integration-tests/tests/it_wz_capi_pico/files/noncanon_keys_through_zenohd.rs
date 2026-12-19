// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! What a router does with a key text not in canon form that a client of the pico C ABI sends:
//! the same scenarios through wz's pico C library and through the real zenoh-pico library, each
//! scenario against a pinned zenohd of its own, and the answers printed as one table.
//!
//! The upstream Rust API refuses such a text at every door that makes a key
//! (`conformance/differential/tests/zenoh_api_noncanon_keys.rs`); zenoh-pico's owned
//! constructors copy it unjudged, and so do wz's, whose put and get send its canon form. Whether a router matches what pico sends is
//! the evidence that decides which of the two answers is the preset's, so each row records, per
//! door, its return code, the keys the subscriber under test was given, whether the router lived,
//! and the router's log lines that name a key of the scenario.
//!
//! "Not given" is read at a marker: a canon key put after the scenario's puts on the same session,
//! subscribed on the subscriber's session after the subscriber under test. A router forwards one
//! face's reliable puts in order, so when the marker arrives every sample routed before it has.
//! Before the puts, the marker is put until one arrives, which holds both declarations at the
//! router and at the publishing session. Every deadline is a stall guard only.
//!
//! Both libraries are opened `RTLD_LOCAL` (`crate::drop_in`): they export the same names, and a
//! process that linked both would run one of them twice.

use std::ffi::{c_void, CString};
use std::process::Command;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use tempfile::NamedTempFile;
use wz_integration_tests::common::{
    wait_for_tcp_accept_alive, zenoh_pico_shared_library, zenohd_binary, ChildGuard,
    PortReservation, ZENOHD_TCP_ACCEPT_BUDGET,
};

use crate::drop_in::{Handle, PicoLib, Slot, Z_CONFIG_CONNECT_KEY, Z_OK};

/// zenoh-pico's code of an invalid argument, which a put or a get of a text with no canon form
/// answers in wz.
const Z_EINVAL: i8 = -75;

/// The stall guard of every wait; no outcome is judged by it.
const STALL: Duration = Duration::from_secs(20);

/// The log lines of one row kept, each cut to this many characters.
const LOG_LINES: usize = 12;
const LOG_WIDTH: usize = 400;

/// One scenario: the subscriber's key text and the texts put, each made by `z_keyexpr_from_str`
/// and, where the scenario says, declared with `z_declare_keyexpr` and used through that; and,
/// where it names one, a queryable's key and the texts asked by `z_get`. Where `relayed`, the
/// publishing session reaches a second zenohd joined to the subscriber's, so the subscriber's
/// declaration reaches it from a router, and its log shows the text that router was sent.
struct Scenario {
    name: &'static str,
    relayed: bool,
    sub: &'static str,
    sub_declared: bool,
    puts: &'static [&'static str],
    put_declared: bool,
    queryable: Option<&'static str>,
    gets: &'static [&'static str],
}

const SCENARIOS: [Scenario; 11] = [
    Scenario {
        name: "s1",
        relayed: false,
        sub: "nc/s1/**/**/b",
        sub_declared: false,
        puts: &["nc/s1/x/b", "nc/s1/x/y/b"],
        put_declared: false,
        queryable: None,
        gets: &[],
    },
    Scenario {
        name: "s2",
        relayed: false,
        sub: "nc/s2/**/*",
        sub_declared: false,
        puts: &["nc/s2/x", "nc/s2/x/y"],
        put_declared: false,
        queryable: None,
        gets: &[],
    },
    Scenario {
        name: "s3",
        relayed: false,
        sub: "nc/s3/x/b",
        sub_declared: false,
        puts: &["nc/s3/**/**/b"],
        put_declared: false,
        queryable: None,
        gets: &[],
    },
    Scenario {
        name: "s4",
        relayed: false,
        sub: "nc/s4/**/**/b",
        sub_declared: true,
        puts: &["nc/s4/x/b"],
        put_declared: false,
        queryable: None,
        gets: &[],
    },
    Scenario {
        name: "s5",
        relayed: false,
        sub: "nc/s5/x/b",
        sub_declared: false,
        puts: &["nc/s5/**/**/b"],
        put_declared: true,
        queryable: None,
        gets: &[],
    },
    // The control: canon texts at every door, which every library and the router take.
    Scenario {
        name: "s6",
        relayed: false,
        sub: "nc/s6/**/b",
        sub_declared: false,
        puts: &["nc/s6/x/b", "nc/s6/x/y/b"],
        put_declared: false,
        queryable: Some("nc/s6/**"),
        gets: &["nc/s6/x/b"],
    },
    // The canon twins of s3 and s5: what a wildcard put the router takes is given.
    Scenario {
        name: "s7",
        relayed: false,
        sub: "nc/s7/x/b",
        sub_declared: false,
        puts: &["nc/s7/**/b"],
        put_declared: false,
        queryable: None,
        gets: &[],
    },
    Scenario {
        name: "s8",
        relayed: false,
        sub: "nc/s8/x/b",
        sub_declared: false,
        puts: &["nc/s8/**/b"],
        put_declared: true,
        queryable: None,
        gets: &[],
    },
    // Texts with no canon form: an empty chunk, and a trailing `/`.
    Scenario {
        name: "s9",
        relayed: false,
        sub: "nc/s9/**",
        sub_declared: false,
        puts: &["nc/s9/a//b"],
        put_declared: false,
        queryable: Some("nc/s9/**"),
        gets: &["nc/s9/a//b"],
    },
    Scenario {
        name: "s10",
        relayed: false,
        sub: "nc/s10/**",
        sub_declared: false,
        puts: &["nc/s10/a/"],
        put_declared: false,
        queryable: Some("nc/s10/**"),
        gets: &["nc/s10/a/"],
    },
    // A subscriber not in canon form, passed on by one zenohd to another: the text a router
    // re-declares it under, verbatim or its canon form, is the second router's to log.
    Scenario {
        name: "s11",
        relayed: true,
        sub: "nc/s11/**/**/b",
        sub_declared: false,
        puts: &["nc/s11/x/b", "nc/s11/x/y/b"],
        put_declared: false,
        queryable: None,
        gets: &[],
    },
];

/// The keys a subscriber was given, or a queryable asked, read through the exports of the library
/// that gave them.
struct Given {
    keyexpr_of: unsafe extern "C" fn(Handle) -> Handle,
    as_view_string: unsafe extern "C" fn(Handle, Handle) -> i8,
    view_string_loan: unsafe extern "C" fn(*const c_void) -> Handle,
    string_data: unsafe extern "C" fn(Handle) -> *const std::ffi::c_char,
    string_len: unsafe extern "C" fn(Handle) -> usize,
    keys: Mutex<Vec<String>>,
}

impl Given {
    fn of_samples(lib: &PicoLib) -> Arc<Self> {
        Self::new(lib, lib.z_sample_keyexpr)
    }

    fn of_queries(lib: &PicoLib) -> Arc<Self> {
        Self::new(lib, lib.z_query_keyexpr)
    }

    fn new(lib: &PicoLib, keyexpr_of: unsafe extern "C" fn(Handle) -> Handle) -> Arc<Self> {
        Arc::new(Self {
            keyexpr_of,
            as_view_string: lib.z_keyexpr_as_view_string,
            view_string_loan: lib.z_view_string_loan,
            string_data: lib.z_string_data,
            string_len: lib.z_string_len,
            keys: Mutex::new(Vec::new()),
        })
    }

    fn keys(&self) -> Vec<String> {
        self.keys.lock().unwrap().clone()
    }

    fn has(&self, key: &str) -> bool {
        self.keys.lock().unwrap().iter().any(|k| k == key)
    }
}

unsafe extern "C" fn on_given(given_to: Handle, ctx: *mut c_void) {
    let given = &*(ctx as *const Given);
    let mut view = Slot::zeroed();
    let key = if (given.as_view_string)((given.keyexpr_of)(given_to), view.ptr()) == Z_OK {
        let text = (given.view_string_loan)(view.as_const());
        let bytes = std::slice::from_raw_parts(
            (given.string_data)(text).cast::<u8>(),
            (given.string_len)(text),
        );
        String::from_utf8_lossy(bytes).into_owned()
    } else {
        "<key unreadable>".to_owned()
    };
    given.keys.lock().unwrap().push(key);
}

unsafe extern "C" fn on_given_drop(ctx: *mut c_void) {
    drop(Arc::from_raw(ctx as *const Given));
}

/// A key the doors made: the owned key, and the declaration made of it when there is one.
struct Key {
    owned: Box<Slot>,
    declared: Option<Box<Slot>>,
}

impl Key {
    /// The key the scenario uses: the declaration where there is one.
    unsafe fn loan(&self, lib: &PicoLib) -> Handle {
        let held = self.declared.as_ref().unwrap_or(&self.owned);
        (lib.z_keyexpr_loan)(held.as_const())
    }

    unsafe fn let_go(mut self, lib: &PicoLib, session: &Slot) {
        if let Some(mut declared) = self.declared.take() {
            (lib.z_undeclare_keyexpr)(
                (lib.z_session_loan)(session.as_const()),
                (lib.z_keyexpr_move)(declared.ptr()),
            );
        }
        (lib.z_keyexpr_drop)((lib.z_keyexpr_move)(self.owned.ptr()));
    }
}

/// `text` made by `z_keyexpr_from_str` and, when `declared`, declared on `session`; each door's
/// return code is written to `doors`, and a refused key is `None`.
unsafe fn make_key(
    lib: &PicoLib,
    session: &Slot,
    text: &str,
    declared: bool,
    doors: &mut Vec<String>,
) -> Option<Key> {
    let text = CString::new(text).unwrap();
    let mut owned = Box::new(Slot::zeroed());
    let rc = (lib.z_keyexpr_from_str)(owned.ptr(), text.as_ptr());
    doors.push(format!("from_str={rc}"));
    if rc != Z_OK {
        return None;
    }
    if !declared {
        return Some(Key {
            owned,
            declared: None,
        });
    }
    let mut declaration = Box::new(Slot::zeroed());
    let rc = (lib.z_declare_keyexpr)(
        (lib.z_session_loan)(session.as_const()),
        declaration.ptr(),
        (lib.z_keyexpr_loan)(owned.as_const()),
    );
    doors.push(format!("declare_keyexpr={rc}"));
    if rc != Z_OK {
        (lib.z_keyexpr_drop)((lib.z_keyexpr_move)(owned.ptr()));
        return None;
    }
    Some(Key {
        owned,
        declared: Some(declaration),
    })
}

/// A subscriber on `key` that writes what it is given to `given`, or the refusal's code.
unsafe fn subscribe(
    lib: &PicoLib,
    session: &Slot,
    key: Handle,
    given: &Arc<Given>,
) -> Result<Box<Slot>, i8> {
    let mut closure = Slot::zeroed();
    assert_eq!(
        (lib.z_closure_sample)(
            closure.ptr(),
            Some(on_given),
            Some(on_given_drop),
            Arc::into_raw(Arc::clone(given)) as *mut c_void,
        ),
        Z_OK
    );
    let mut subscriber = Box::new(Slot::zeroed());
    let rc = (lib.z_declare_subscriber)(
        (lib.z_session_loan)(session.as_const()),
        subscriber.ptr(),
        key,
        (lib.z_closure_sample_move)(closure.ptr()),
        std::ptr::null(),
    );
    if rc == Z_OK {
        Ok(subscriber)
    } else {
        Err(rc)
    }
}

/// A queryable on `key` that writes the keys it is asked to `asked`, or the refusal's code.
unsafe fn answer(
    lib: &PicoLib,
    session: &Slot,
    key: Handle,
    asked: &Arc<Given>,
) -> Result<Box<Slot>, i8> {
    let mut closure = Slot::zeroed();
    assert_eq!(
        (lib.z_closure_query)(
            closure.ptr(),
            Some(on_given),
            Some(on_given_drop),
            Arc::into_raw(Arc::clone(asked)) as *mut c_void,
        ),
        Z_OK
    );
    let mut queryable = Box::new(Slot::zeroed());
    let rc = (lib.z_declare_queryable)(
        (lib.z_session_loan)(session.as_const()),
        queryable.ptr(),
        key,
        (lib.z_closure_query_move)(closure.ptr()),
        std::ptr::null(),
    );
    if rc == Z_OK {
        Ok(queryable)
    } else {
        Err(rc)
    }
}

unsafe extern "C" fn on_reply(_reply: Handle, _ctx: *mut c_void) {}

/// A get of `key`, whose replies, of which the queryables here send none, are let go of.
unsafe fn get(lib: &PicoLib, session: &Slot, key: Handle) -> i8 {
    let mut closure = Slot::zeroed();
    assert_eq!(
        (lib.z_closure_reply)(closure.ptr(), Some(on_reply), None, std::ptr::null_mut()),
        Z_OK
    );
    (lib.z_get)(
        (lib.z_session_loan)(session.as_const()),
        key,
        c"".as_ptr(),
        (lib.z_closure_reply_move)(closure.ptr()),
        std::ptr::null_mut(),
    )
}

unsafe fn put(lib: &PicoLib, session: &Slot, key: Handle) -> i8 {
    let mut bytes = Slot::zeroed();
    assert_eq!(
        (lib.z_bytes_copy_from_buf)(bytes.ptr(), b"nc".as_ptr(), 2),
        Z_OK
    );
    (lib.z_put)(
        (lib.z_session_loan)(session.as_const()),
        key,
        (lib.z_bytes_move)(bytes.ptr()),
        std::ptr::null(),
    )
}

/// A client session of `lib` to the router at `endpoint`, opened once the router takes one.
unsafe fn connect(lib: &PicoLib, endpoint: &CString) -> Box<Slot> {
    let deadline = Instant::now() + STALL;
    loop {
        if let Some(session) = lib.open_session(Z_CONFIG_CONNECT_KEY, endpoint) {
            return session;
        }
        assert!(
            Instant::now() < deadline,
            "no session of the library reached the router at {endpoint:?}"
        );
        std::thread::sleep(Duration::from_millis(50));
    }
}

/// A pinned zenohd on a loopback port, its log at `z=debug` in a file of its own.
struct Router {
    guard: ChildGuard,
    log: NamedTempFile,
    port: u16,
}

impl Router {
    fn start() -> Self {
        Self::start_joined(None)
    }

    /// A router that, when `to` names one, connects to it as a router of the same network.
    fn start_joined(to: Option<&Router>) -> Self {
        let reservation = PortReservation::pick();
        let port = reservation.port();
        let log = NamedTempFile::new().expect("zenohd log file");
        let out = log.reopen().expect("zenohd log writer");
        let err = out.try_clone().expect("dup zenohd log writer");
        let mut command = Command::new(zenohd_binary());
        if let Some(to) = to {
            command.arg("-e").arg(format!("tcp/127.0.0.1:{}", to.port));
        }
        let child = command
            .arg("-l")
            .arg(format!("tcp/127.0.0.1:{port}"))
            .arg("--no-multicast-scouting")
            .arg("--rest-http-port")
            .arg("none")
            .env("RUST_LOG", "z=debug")
            .stdout(out)
            .stderr(err)
            .spawn()
            .expect("spawn zenohd");
        let held = log.reopen().expect("zenohd log reader");
        let mut guard = ChildGuard::wrap("zenohd (reference router)", child).holding(held);
        if let Err(e) = wait_for_tcp_accept_alive(guard.child_mut(), port, ZENOHD_TCP_ACCEPT_BUDGET)
        {
            panic!("zenohd (reference router): {e}");
        }
        drop(reservation);
        Self { guard, log, port }
    }

    fn endpoint(&self) -> CString {
        CString::new(format!("tcp/127.0.0.1:{}", self.port)).unwrap()
    }

    /// Whether the router still runs.
    fn alive(&mut self) -> bool {
        matches!(self.guard.child_mut().try_wait(), Ok(None))
    }

    /// The router's warnings and errors, and its lines that register a subscriber of
    /// `scenario` or route a put of it to a client face, escape sequences and the link's span
    /// taken out.
    fn lines_naming(&self, scenario: &str) -> Vec<String> {
        let needle = format!("nc/{scenario}/");
        let log = std::fs::read_to_string(self.log.path()).unwrap_or_default();
        log.lines()
            .map(plain)
            .filter(|line| {
                line.contains(" WARN ")
                    || line.contains(" ERROR ")
                    || (line.contains(&needle)
                        && (line.contains("register_subscriber{")
                            || line.contains("register_queryable{")
                            || line.contains("compute_data_route{self=south:0:client")
                            || line.contains("compute_query_route{self=south:0:client")))
            })
            .take(LOG_LINES)
            .map(|line| without_link_span(&line).chars().take(LOG_WIDTH).collect())
            .collect()
    }
}

/// `line` without its terminal colour sequences.
fn plain(line: &str) -> String {
    let mut out = String::with_capacity(line.len());
    let mut chars = line.chars();
    while let Some(c) = chars.next() {
        if c == '\u{1b}' {
            for d in chars.by_ref() {
                if d.is_ascii_alphabetic() {
                    break;
                }
            }
        } else {
            out.push(c);
        }
    }
    out
}

/// `line` without the `demux{..}:` span that names the link it was read from.
fn without_link_span(line: &str) -> String {
    match line.find("demux{") {
        Some(start) => match line[start..].find("}:") {
            Some(end) => format!("{}{}", &line[..start], &line[start + end + 2..]),
            None => line.to_owned(),
        },
        None => line.to_owned(),
    }
}

/// What one library answered in one scenario.
struct Row {
    library: &'static str,
    scenario: &'static str,
    sub_doors: Vec<String>,
    puts: Vec<(&'static str, Vec<String>)>,
    warm: bool,
    marker: bool,
    given: Vec<String>,
    asked: Vec<String>,
    router_alive: bool,
    log: Vec<String>,
}

impl Row {
    fn print(&self) {
        println!(
            "row {} {}: sub [{}] sends [{}] warm={} marker={} given {:?} asked {:?} router_alive={}",
            self.library,
            self.scenario,
            self.sub_doors.join(" "),
            self.puts
                .iter()
                .map(|(text, doors)| format!("{text}: {}", doors.join(" ")))
                .collect::<Vec<_>>()
                .join("; "),
            self.warm,
            self.marker,
            self.given,
            self.asked,
            self.router_alive,
        );
        for line in &self.log {
            println!("    zenohd {line}");
        }
    }
}

/// Waits until `given` holds `key`; false at the stall guard.
fn arrived(given: &Given, key: &str) -> bool {
    let deadline = Instant::now() + STALL;
    while Instant::now() < deadline {
        if given.has(key) {
            return true;
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    false
}

/// `scenario` played by `lib` against a router of its own.
unsafe fn play(lib: &PicoLib, library: &'static str, scenario: &Scenario) -> Row {
    let mut router = Router::start();
    let second = scenario
        .relayed
        .then(|| Router::start_joined(Some(&router)));
    let endpoint = router.endpoint();
    let mut subscribing = connect(lib, &endpoint);
    let mut publishing = connect(lib, &second.as_ref().unwrap_or(&router).endpoint());
    let mut row = Row {
        library,
        scenario: scenario.name,
        sub_doors: Vec::new(),
        puts: Vec::new(),
        warm: false,
        marker: false,
        given: Vec::new(),
        asked: Vec::new(),
        router_alive: false,
        log: Vec::new(),
    };

    let given = Given::of_samples(lib);
    let sub_key = make_key(
        lib,
        &subscribing,
        scenario.sub,
        scenario.sub_declared,
        &mut row.sub_doors,
    );
    let mut subscriber = None;
    if let Some(key) = &sub_key {
        match subscribe(lib, &subscribing, key.loan(lib), &given) {
            Ok(held) => {
                row.sub_doors.push(format!("declare_subscriber={Z_OK}"));
                subscriber = Some(held);
            }
            Err(rc) => row.sub_doors.push(format!("declare_subscriber={rc}")),
        }
    }

    let asked = Given::of_queries(lib);
    let mut queryable = None;
    if let Some(text) = scenario.queryable {
        let text = CString::new(text).unwrap();
        let view = lib.keyexpr(&text);
        match answer(
            lib,
            &subscribing,
            (lib.z_view_keyexpr_loan)(view.as_const()),
            &asked,
        ) {
            Ok(held) => queryable = Some(held),
            Err(rc) => panic!("{library}: the canon queryable was refused: {rc}"),
        }
    }

    // The marker's subscriber is declared after the ones under test, on the same session.
    let marks = Given::of_samples(lib);
    let mark_all = CString::new(format!("ncm/{}/*", scenario.name)).unwrap();
    let mark_view = lib.keyexpr(&mark_all);
    let mut mark_sub = subscribe(
        lib,
        &subscribing,
        (lib.z_view_keyexpr_loan)(mark_view.as_const()),
        &marks,
    )
    .unwrap_or_else(|rc| panic!("{library}: the marker's canon subscriber was refused: {rc}"));
    let warm_text = format!("ncm/{}/warm", scenario.name);
    let after_text = format!("ncm/{}/after", scenario.name);
    let warm_key = CString::new(warm_text.as_str()).unwrap();
    let after_key = CString::new(after_text.as_str()).unwrap();
    let warm_view = lib.keyexpr(&warm_key);
    let after_view = lib.keyexpr(&after_key);

    let deadline = Instant::now() + STALL;
    while Instant::now() < deadline {
        put(
            lib,
            &publishing,
            (lib.z_view_keyexpr_loan)(warm_view.as_const()),
        );
        if marks.has(&warm_text) {
            row.warm = true;
            break;
        }
        std::thread::sleep(Duration::from_millis(50));
    }

    let mut put_keys = Vec::new();
    if row.warm {
        for text in scenario.puts {
            let mut doors = Vec::new();
            if let Some(key) = make_key(lib, &publishing, text, scenario.put_declared, &mut doors) {
                let rc = put(lib, &publishing, key.loan(lib));
                doors.push(format!("put={rc}"));
                put_keys.push(key);
            }
            row.puts.push((text, doors));
        }
        for text in scenario.gets {
            let mut doors = Vec::new();
            if let Some(key) = make_key(lib, &publishing, text, false, &mut doors) {
                let rc = get(lib, &publishing, key.loan(lib));
                doors.push(format!("get={rc}"));
                put_keys.push(key);
            }
            row.puts.push((text, doors));
        }
        put(
            lib,
            &publishing,
            (lib.z_view_keyexpr_loan)(after_view.as_const()),
        );
        row.marker = arrived(&marks, &after_text);
    }
    row.given = given.keys();
    row.asked = asked.keys();
    row.router_alive = router.alive();

    if let Some(mut held) = subscriber {
        (lib.z_undeclare_subscriber)((lib.z_subscriber_move)(held.ptr()));
    }
    if let Some(mut held) = queryable {
        (lib.z_undeclare_queryable)((lib.z_queryable_move)(held.ptr()));
    }
    (lib.z_undeclare_subscriber)((lib.z_subscriber_move)(mark_sub.ptr()));
    for key in put_keys {
        key.let_go(lib, &publishing);
    }
    if let Some(key) = sub_key {
        key.let_go(lib, &subscribing);
    }
    lib.close(&mut publishing);
    lib.close(&mut subscribing);
    row.log = router.lines_naming(scenario.name);
    if let Some(second) = &second {
        row.log.extend(
            second
                .lines_naming(scenario.name)
                .into_iter()
                .map(|line| format!("(second) {line}")),
        );
    }
    row
}

// wz-proves: api-compat-pico wz->pico partial
#[test]
#[ignore = "binary-dep e2e (zenohd, the CMake-built libzenohpico.so); Layer E runs via --ignored"]
fn a_router_answers_what_each_pico_library_sends_of_a_key_not_in_canon_form() {
    let libraries = [
        ("wz", PicoLib::open()),
        ("zenoh-pico", PicoLib::open_at(&zenoh_pico_shared_library())),
    ];
    let mut rows = Vec::new();
    for (library, lib) in &libraries {
        for scenario in &SCENARIOS {
            // SAFETY: every value the exports are handed is one this file made with them, let go
            // of once, before its session closes.
            rows.push(unsafe { play(lib, library, scenario) });
        }
    }
    for row in &rows {
        row.print();
    }
    let control = SCENARIOS.iter().find(|s| s.name == "s6").unwrap();
    for row in rows.iter().filter(|row| row.scenario == control.name) {
        assert!(
            row.marker
                && control
                    .puts
                    .iter()
                    .all(|put| row.given.iter().any(|k| k == put)),
            "{}: the canon control was not delivered, so no other row of the table reads",
            row.library
        );
    }
    let row_of = |library: &str, scenario: &str| {
        rows.iter()
            .find(|row| row.library == library && row.scenario == scenario)
            .unwrap()
    };
    // The same: a subscriber the session declares on a text not in canon form is declared as
    // given, and the router gives it what it gives zenoh-pico's.
    for name in ["s1", "s2", "s4", "s11"] {
        let (wz, pico) = (row_of("wz", name), row_of("zenoh-pico", name));
        assert!(wz.marker && pico.marker, "{name}: a marker was lost");
        assert_eq!(wz.given, pico.given, "{name}: the same, as zenoh-pico's");
    }
    // A stronger guarantee: a put on a text not in canon form is sent in its canon form, which
    // the router gives the subscriber; zenoh-pico's text as given the router drops.
    for (name, form) in [("s3", "nc/s3/**/b"), ("s5", "nc/s5/**/b")] {
        let (wz, pico) = (row_of("wz", name), row_of("zenoh-pico", name));
        assert!(wz.marker && pico.marker, "{name}: a marker was lost");
        assert_eq!(wz.given, [form], "{name}: the canon form is given");
        assert!(pico.given.is_empty(), "{name}: zenoh-pico's is dropped");
    }
    // The same: a text with no canon form reaches nobody. wz refuses its put and get before
    // anything is sent; zenoh-pico sends it and the router drops it.
    for name in ["s9", "s10"] {
        let (wz, pico) = (row_of("wz", name), row_of("zenoh-pico", name));
        assert!(wz.marker && pico.marker, "{name}: a marker was lost");
        for row in [wz, pico] {
            assert!(
                row.given.is_empty() && row.asked.is_empty(),
                "{name}: {} reached somebody",
                row.library
            );
        }
        let sent: Vec<&String> = wz
            .puts
            .iter()
            .flat_map(|(_, doors)| doors.iter())
            .filter(|door| door.starts_with("put=") || door.starts_with("get="))
            .collect();
        assert!(
            !sent.is_empty()
                && sent
                    .iter()
                    .all(|door| door.ends_with(&format!("={Z_EINVAL}"))),
            "{name}: wz's put and get answer Z_EINVAL: {sent:?}"
        );
    }
    // The same: a zenoh router passes a subscriber on to another router under the text it was
    // declared with, as a wz router does under its `router-declared-key` default, `as-given`;
    // under `canon` a wz router passes on its canon form
    // (`a_subscriber_declared_on_a_key_not_in_canon_form_is_passed_on_as_the_policy_says` in
    // wz-router-core).
    for library in ["wz", "zenoh-pico"] {
        assert!(
            row_of(library, "s11")
                .log
                .iter()
                .any(|line| line.starts_with("(second)")
                    && line.contains("register_subscriber{self=north res=nc/s11/**/**/b}")),
            "{library}: the second zenohd was not passed the text as declared"
        );
    }
}

/// An owned key of `lib` made by `z_keyexpr_from_str` of `text`, as both libraries take a text
/// not in canon form, and the answer `z_keyexpr_includes` gives of `superset` over `subset`.
unsafe fn includes(lib: &PicoLib, superset: &str, subset: &str) -> bool {
    let keys: Vec<Box<Slot>> = [superset, subset]
        .into_iter()
        .map(|text| {
            let text = CString::new(text).unwrap();
            let mut owned = Box::new(Slot::zeroed());
            assert_eq!(
                (lib.z_keyexpr_from_str)(owned.ptr(), text.as_ptr()),
                Z_OK,
                "{text:?} is taken as given"
            );
            owned
        })
        .collect();
    let answer = (lib.z_keyexpr_includes)(
        (lib.z_keyexpr_loan)(keys[0].as_const()),
        (lib.z_keyexpr_loan)(keys[1].as_const()),
    );
    for mut key in keys {
        (lib.z_keyexpr_drop)((lib.z_keyexpr_move)(key.ptr()));
    }
    answer
}

/// A preset defect, fixed: the three keys not in canon form whose inclusion the matcher reads
/// apart from their canon form's, asked of each library's `z_keyexpr_includes`. Each covers its
/// subset as its canon form does, and wz answers so; zenoh-pico reads the text as it is held and
/// answers false.
// wz-proves: none -- pins a wz/pico DIVERGENCE in includes; a locked disagreement is no proof
#[test]
#[ignore = "binary-dep (the CMake-built libzenohpico.so); Layer E runs via --ignored"]
fn zenoh_pico_misreads_what_a_key_not_in_canon_form_includes_and_wz_does_not() {
    let libraries = [
        ("wz", PicoLib::open()),
        ("zenoh-pico", PicoLib::open_at(&zenoh_pico_shared_library())),
    ];
    for (superset, subset) in [("**/*", "a/**"), ("a/$*", "a/*"), ("a/$*/b", "a/*/b")] {
        for (library, lib) in &libraries {
            // SAFETY: the keys are made, lent and dropped by the library's own exports.
            let answer = unsafe { includes(lib, superset, subset) };
            println!("includes {library}: {superset} over {subset} = {answer}");
        }
        // SAFETY: as above.
        assert!(
            unsafe { includes(&libraries[0].1, superset, subset) },
            "wz: {superset} covers {subset} as its canon form does"
        );
        // SAFETY: as above.
        assert!(
            !unsafe { includes(&libraries[1].1, superset, subset) },
            "zenoh-pico: {superset} over {subset} answered as its canon form, so no defect is left"
        );
    }
}

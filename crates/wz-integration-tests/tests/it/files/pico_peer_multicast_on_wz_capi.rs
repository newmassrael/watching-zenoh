// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! Open-debt item 913 — upstream's own multicast peer test, `tests/z_test_peer_multicast.c`,
//! run against wz's pico drop-in.
//!
//! The program is upstream's and unmodified: four sessions in one process, each opened with
//! `mode=peer` and `listen=udp/224.0.0.224:7447#iface=lo`, each declaring a subscriber and a
//! queryable on `test/**`, publishing five times and getting five times on a key of its own,
//! and each asserting that its subscriber and its queryable heard at least fifteen times, five
//! from each of the other three. So a pass needs every session to have joined the group, every
//! put to reach the other three, and every get to reach their queryables and END on their
//! finals: the program reads each get's replies with `z_recv` until the channel closes, which it
//! does when the last member's final has come.
//!
//! ## What the harness adds, and why it is not a change to the program
//!
//! The program starts its four sessions with `_z_task_init` and joins them with
//! `_z_task_join`, which are pico's own system layer and not its API: a drop-in for the API
//! owes neither, and wz's does not export them. The harness compiles one C file that defines
//! the two on POSIX threads, as pico's unix system layer does
//! (`vendor/zenoh-pico/src/system/unix/system.c`), and then `#include`s upstream's file
//! verbatim, so every line of the test is upstream's.
//!
//! ## The calibration
//!
//! The same program against the real `libzenohpico.so` runs first. Multicast on the loopback
//! interface depends on the host, and a run where the reference fails says the environment
//! cannot carry the test, not that the drop-in is wrong.
//!
//! ## What a pass is read from
//!
//! Its exit status is not enough: a session that cannot open prints `Unable to open session!`
//! and returns from its thread before the asserts, and a header set that misses one of the
//! test's switches compiles a stub `main` that prints `Missing config token` and exits 0. So
//! each run is read for both, and for the receive lines each session prints.
//!
//! ## Across the two implementations
//!
//! Upstream's test runs four sessions of ONE library, so it cannot tell a wz group from a
//! wz-only dialect. Three legs below put the real zenoh-pico CLI on the same group as wz's
//! drop-in: the real `z_pub` heard by upstream's `z_sub.c` on wz, upstream's `z_pub.c` on wz
//! heard by the real `z_sub`, and upstream's `z_info.c`, once on each library, reporting the
//! same real publisher. The last is a difference of two runs: every `transport{...}` and
//! `link{...}` line the real library prints about the member must be the line wz prints, so
//! the labels (the member's address as `dst`, the UDP link's fixed properties) are pico's own and
//! not a reading of them, but for the two answers the cells of a group's member judge apart: the
//! joined endpoint as `src`, and the link's group.

use std::collections::BTreeSet;
use std::fs::File;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::Duration;
use wz_codegen_build::{enter_network, libtest_name, NetworkRun};

use wz_integration_tests::bounded::BoundedOutput as _;
use wz_integration_tests::common::{
    compile_pico_example_against_wz_capi, compile_pico_example_against_wz_capi_in,
    compile_pico_source, graceful_terminate, group_declarations, group_puts, read_captured,
    wait_for_substring, zenoh_pico_cli_binary, zenoh_pico_include_dirs, zenoh_pico_library_dir,
    zenoh_pico_mcdecl_cli_binary, zenoh_pico_mcdecl_library_dir, ChildGuard, PicoHeaderArm,
};
use wz_integration_tests::two_libraries::{
    each_its_own, member_ends_apart, Answer, JudgedCell, MemberEnds,
};

/// The program sleeps 5 s, puts for 5 s, gets for 5 s and sleeps 5 s more in each of its
/// four threads, and its `main` waits 20 s before joining them: about 25 s when every get
/// ends on its finals, and 70 s or more if every get waits out its 10 s timeout instead.
const RUN_BOUND: Duration = Duration::from_secs(150);

/// Longer than a run whose gets end on their finals takes, shorter than one whose five gets
/// per session each wait out the 10 s timeout: what tells the two apart.
const ENDS_ON_FINALS: Duration = Duration::from_secs(55);

/// How many sessions the program opens, and how many times each hears each of the others.
const SESSIONS: usize = 4;
const PER_PEER: usize = 5;

/// Upstream's test, in the vendored tree.
fn upstream_test() -> PathBuf {
    let src = wz_codegen_build::data("vendor/zenoh-pico/tests/z_test_peer_multicast.c");
    assert!(
        src.is_file(),
        "upstream zenoh-pico test {} missing; run `git submodule update --init vendor/zenoh-pico`",
        src.display()
    );
    src
}

/// The C file wz's run compiles: pico's two task functions on POSIX threads, then upstream's
/// test, included whole.
fn with_task_functions(dir: &Path) -> PathBuf {
    let wrapper = dir.join("z_test_peer_multicast.c");
    let text = format!(
        "#include <pthread.h>\n\
         #include \"zenoh-pico.h\"\n\
         \n\
         z_result_t _z_task_init(_z_task_t *task, z_task_attr_t *attr, void *(*fun)(void *), void *arg) {{\n\
         \x20   return pthread_create(task, attr, fun, arg) == 0 ? _Z_RES_OK : _Z_ERR_GENERIC;\n\
         }}\n\
         \n\
         z_result_t _z_task_join(_z_task_t *task) {{\n\
         \x20   return pthread_join(*task, NULL) == 0 ? _Z_RES_OK : _Z_ERR_GENERIC;\n\
         }}\n\
         \n\
         #include \"{}\"\n",
        upstream_test().display()
    );
    std::fs::write(&wrapper, text).expect("write the harness C file");
    wrapper
}

/// Run `exe` to its end and return what it printed, checked for a stub, a session that did
/// not open, and the receive lines of every session.
fn run_and_read(label: &str, exe: &Path) -> String {
    let started = std::time::Instant::now();
    let out = Command::new("stdbuf")
        .args(["-oL", "-eL"])
        .arg(exe)
        .output_within(RUN_BOUND)
        .unwrap_or_else(|e| panic!("{label}: cannot start {}: {e}", exe.display()));
    let took = started.elapsed();
    let printed = format!(
        "{}{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    assert!(
        !printed.contains("Missing config token"),
        "{label}: the program compiled to its stub main; the header set misses one of its \
         switches\n{printed}"
    );
    assert!(
        !printed.contains("Unable to"),
        "{label}: a session failed a call before the asserts\n{printed}"
    );
    assert!(
        out.status.success(),
        "{label}: exited {:?}\n{printed}",
        out.status
    );
    for id in 0..SESSIONS {
        for (what, line) in [
            ("subscriber", format!(">> [Subscriber {id}] Received")),
            ("queryable", format!(" >> [Queryable {id}] Received")),
        ] {
            let heard = printed.matches(&line).count();
            assert!(
                heard >= (SESSIONS - 1) * PER_PEER,
                "{label}: session {id}'s {what} heard {heard} times, fewer than {} \
                 (five from each of the other three)\n{printed}",
                (SESSIONS - 1) * PER_PEER
            );
        }
        // Each get is answered: the other three reply on the same key, and the get's default
        // consolidation keeps one reply per key, so a session reads one per get. MEASURED on the
        // real library first: five per session, where the replies of three would be fifteen.
        let replies = printed
            .matches(&format!(">> [Query {id}] Received"))
            .count();
        assert!(
            replies >= PER_PEER,
            "{label}: session {id}'s five gets were answered {replies} times; each is answered \
             once its replies are consolidated\n{printed}"
        );
    }
    assert!(
        took < ENDS_ON_FINALS,
        "{label}: the run took {took:?}, the time of gets that waited out their timeout rather \
         than ending on the members' finals\n{printed}"
    );
    printed
}

/// The calibration: upstream's test against upstream's library, on this host.
// wz-proves: none -- the calibration: upstream's program on upstream's library says whether this host carries a loopback group, and runs no wz code
#[test]
#[ignore = "joins a multicast group on the loopback interface; run by run-ci Layer M"]
fn upstream_peer_multicast_test_passes_against_real_pico() {
    if enter_network(
        "multicast-loopback",
        &libtest_name!(upstream_peer_multicast_test_passes_against_real_pico),
        &[wz_codegen_build::ZENOH_PICO_FIXTURE],
    ) == NetworkRun::RanInChild
    {
        return;
    }
    let dir = tempfile::tempdir().expect("tempdir for the compiled test");
    let exe = compile_pico_source(
        &upstream_test(),
        dir.path(),
        &zenoh_pico_include_dirs(),
        &zenoh_pico_library_dir(),
        "zenohpico",
    )
    .unwrap_or_else(|diag| {
        panic!("upstream's test does not build against upstream's library\n{diag}")
    });
    run_and_read("z_test_peer_multicast on libzenohpico", &exe);
}

/// The claim: the same program against wz's pico drop-in.
// wz-proves: none -- upstream's own self-asserting test against wz; all four group members are wz, so no foreign party speaks
#[test]
#[ignore = "joins a multicast group on the loopback interface; run by run-ci Layer M"]
fn upstream_peer_multicast_test_passes_against_wz_capi_pico() {
    if enter_network(
        "multicast-loopback",
        &libtest_name!(upstream_peer_multicast_test_passes_against_wz_capi_pico),
        &[
            wz_codegen_build::ZENOH_PICO_FIXTURE,
            wz_integration_tests::common::PicoLibraryForm::stated().fixture(),
        ],
    ) == NetworkRun::RanInChild
    {
        return;
    }
    let dir = tempfile::tempdir().expect("tempdir for the compiled test");
    let arm = PicoHeaderArm::MultiThreaded;
    let cdylib = arm.wz_cdylib();
    let libdir = cdylib.parent().expect("the cdylib has a directory");
    let exe = compile_pico_source(
        &with_task_functions(dir.path()),
        dir.path(),
        &arm.include_dirs(),
        libdir,
        "wz_capi_pico",
    )
    .unwrap_or_else(|diag| {
        panic!(
            "upstream's z_test_peer_multicast.c does not build against wz's pico drop-in, so the \
             drop-in is not one for it\n{diag}"
        )
    });
    run_and_read("z_test_peer_multicast on wz-capi-pico", &exe);
}

/// The calibration with pico's `Z_FEATURE_MULTICAST_DECLARATIONS=1`: upstream's test against
/// upstream's library built with the switch, whose sessions then declare keyexprs, ask for the
/// members' declarations and obey their write filters on the group.
// wz-proves: none -- the calibration: upstream's program on upstream's switched-on library says whether this host carries the group with the switch, and runs no wz code
#[test]
#[ignore = "joins a multicast group on the loopback interface; run by run-ci Layer M"]
fn upstream_peer_multicast_test_with_multicast_declarations_passes_against_real_pico() {
    if enter_network(
        "multicast-loopback",
        &libtest_name!(
            upstream_peer_multicast_test_with_multicast_declarations_passes_against_real_pico
        ),
        &[wz_codegen_build::ZENOH_PICO_FIXTURE],
    ) == NetworkRun::RanInChild
    {
        return;
    }
    let dir = tempfile::tempdir().expect("tempdir for the compiled test");
    let exe = compile_pico_source(
        &upstream_test(),
        dir.path(),
        &PicoHeaderArm::McastDeclarations.include_dirs(),
        &zenoh_pico_mcdecl_library_dir(),
        "zenohpico",
    )
    .unwrap_or_else(|diag| {
        panic!("upstream's test does not build against upstream's switched-on library\n{diag}")
    });
    run_and_read(
        "z_test_peer_multicast on libzenohpico (multicast declarations)",
        &exe,
    );
}

/// The claim with the switch: the same program against wz's drop-in built with
/// `multicast-declarations`.
// wz-proves: none -- upstream's own self-asserting test against wz; all four group members are wz, so no foreign party speaks
#[test]
#[ignore = "joins a multicast group on the loopback interface; run by run-ci Layer M"]
fn upstream_peer_multicast_test_with_multicast_declarations_passes_against_wz_capi_pico() {
    if enter_network(
        "multicast-loopback",
        &libtest_name!(
            upstream_peer_multicast_test_with_multicast_declarations_passes_against_wz_capi_pico
        ),
        &[
            wz_codegen_build::ZENOH_PICO_FIXTURE,
            wz_integration_tests::common::PicoLibraryForm::stated().fixture(),
        ],
    ) == NetworkRun::RanInChild
    {
        return;
    }
    let dir = tempfile::tempdir().expect("tempdir for the compiled test");
    let arm = PicoHeaderArm::McastDeclarations;
    let cdylib = arm.wz_cdylib();
    let libdir = cdylib.parent().expect("the cdylib has a directory");
    let exe = compile_pico_source(
        &with_task_functions(dir.path()),
        dir.path(),
        &arm.include_dirs(),
        libdir,
        "wz_capi_pico",
    )
    .unwrap_or_else(|diag| {
        panic!(
            "upstream's z_test_peer_multicast.c does not build against wz's switched-on drop-in\n\
             {diag}"
        )
    });
    run_and_read(
        "z_test_peer_multicast on wz-capi-pico (multicast declarations)",
        &exe,
    );
}

/// The group the cross legs share: a port of its own, so a leg never hears upstream's test
/// above, and the loopback interface, as upstream's test joins.
const CROSS_GROUP: &str = "udp/224.0.0.225:7449#iface=lo";

/// How long a member waits to hear another: two of pico's 2.5 s JOIN intervals and the
/// one-second cadence of `z_pub`, with room.
const HEARD_WITHIN: Duration = Duration::from_secs(30);

/// The cross group's address, joined by the recorder on the loopback interface.
const CROSS_ADDR: ([u8; 4], u16) = ([224, 0, 0, 225], 7449);

/// Every datagram sent to the cross group while `exe` ran with `args`, read by a socket of this
/// test's own that joins it on loopback. `SO_REUSEADDR` is load-bearing: the program binds the
/// same port, and without the option the second socket on a multicast port receives nothing.
fn recorded_on_group(label: &str, exe: &Path, args: &[&str]) -> Vec<Vec<u8>> {
    recorded_while_running(&[(label, exe, args)])
}

/// One program the recorder runs on the group: its label, its build, its arguments.
type OnGroup<'a> = (&'a str, &'a Path, &'a [&'a str]);

/// Every datagram sent to the cross group while `programs` ran together, started in order.
fn recorded_while_running(programs: &[OnGroup<'_>]) -> Vec<Vec<u8>> {
    let raw = socket2::Socket::new(
        socket2::Domain::IPV4,
        socket2::Type::DGRAM,
        Some(socket2::Protocol::UDP),
    )
    .expect("open a UDP socket");
    raw.set_reuse_address(true).expect("SO_REUSEADDR");
    raw.bind(&std::net::SocketAddrV4::new(std::net::Ipv4Addr::UNSPECIFIED, CROSS_ADDR.1).into())
        .expect("bind the group's port");
    let socket: std::net::UdpSocket = raw.into();
    socket
        .join_multicast_v4(&CROSS_ADDR.0.into(), &std::net::Ipv4Addr::LOCALHOST)
        .expect("join the group on loopback");
    socket
        .set_read_timeout(Some(Duration::from_millis(200)))
        .expect("a read timeout, so a silent group cannot hang this test");
    let mut children: Vec<_> = programs
        .iter()
        .map(|(label, exe, args)| spawn_on_group(label, exe, args))
        .collect();
    let mut datagrams = Vec::new();
    let mut buf = [0u8; 65_535];
    let until = std::time::Instant::now() + Duration::from_secs(6);
    while std::time::Instant::now() < until {
        if let Ok((n, _)) = socket.recv_from(&mut buf) {
            datagrams.push(buf[..n].to_vec());
        }
    }
    for (child, _out) in children.iter_mut().rev() {
        graceful_terminate(child.child_mut(), Duration::from_secs(5));
    }
    datagrams
}

/// The one Interest a session of wz's drop-in asks the group it joins beside what upstream's
/// program declares: the subscribers and queryables its members declared before it joined, and
/// each one after.
const ASKED_BESIDE: &str = "Interest(1, [current,future,subscribers,queryables], )";

/// The Interest by which a session of zenoh-pico built with
/// `Z_FEATURE_MULTICAST_DECLARATIONS` pulls the keyexprs of the group it joins, and the one a
/// session of wz's drop-in asks in its place, which is [`ASKED_BESIDE`]'s with the keyexprs in it.
const PULLED: &str = "Interest(1, [current,keyexprs], )";
const PULLED_WITH_ASKED: &str = "Interest(1, [current,future,keyexprs,subscribers,queryables], )";

/// `declarations` with each entity and Interest numbered from `first` in place of the least id
/// among them. Those ids are of one count, which a session of zenoh-pico starts at 1 and a session
/// of wz that joins a group at a place of its own, as a zenoh-pico member keeps what every
/// member declared in one table by the id alone (`vendor/zenoh-pico/src/session/liveliness.c` @
/// `ret = _z_keyexpr_equals(pkeyexpr, &ke) ? _Z_RES_OK : _Z_ERR_KEYEXPR_NOT_MATCH;`). A keyexpr's
/// id is of a table of its own and stands as it is.
fn numbered_from(first: u64, declarations: &BTreeSet<String>) -> BTreeSet<String> {
    /// The name before a declaration's id, the id and what follows it; `None` for a keyexpr's.
    fn parts(declaration: &str) -> Option<(&str, u64, &str)> {
        let (name, rest) = declaration.split_once('(')?;
        let (id, rest) = rest.split_once(',')?;
        if name.ends_with("kexpr") {
            return None;
        }
        Some((name, id.parse().ok()?, rest))
    }
    let least = declarations
        .iter()
        .filter_map(|declaration| parts(declaration))
        .map(|(_, id, _)| id)
        .min();
    declarations
        .iter()
        .map(|declaration| match (parts(declaration), least) {
            (Some((name, id, rest)), Some(least)) => {
                format!("{name}({},{rest}", id - least + first)
            }
            _ => declaration.clone(),
        })
        .collect()
}

/// Upstream's `z_sub.c`, `z_queryable.c` and `z_liveliness.c` put the same declarations on the
/// group on wz's drop-in as on the real library, behind the one Interest wz asks beside them
/// ([`ASKED_BESIDE`]) and numbered from it. The real library sends a session's declarations over
/// whatever transport it holds (`vendor/zenoh-pico/src/net/primitives.c` @
/// `z_result_t _z_send_declare(`), its multicast declarations switch left at its default 0.
///
/// # Control
///
/// The reference must put something on the group for each program, or there is nothing to
/// compare: each set is required to name the program's key.
// wz-proves: api-compat-pico wz->pico partial
#[test]
#[ignore = "joins a multicast group on the loopback interface; run by run-ci Layer M"]
fn upstream_examples_on_wz_declare_on_a_multicast_group_as_the_real_library_does() {
    if enter_network(
        "multicast-loopback",
        &libtest_name!(
            upstream_examples_on_wz_declare_on_a_multicast_group_as_the_real_library_does
        ),
        &[
            wz_codegen_build::ZENOH_PICO_FIXTURE,
            wz_integration_tests::common::PicoLibraryForm::stated().fixture(),
        ],
    ) == NetworkRun::RanInChild
    {
        return;
    }
    let dir = tempfile::tempdir().expect("tempdir for the compiled examples");
    let mut differ = Vec::new();
    for (example, key, args) in [
        ("z_sub", "demo/mc/**", ["-k", "demo/mc/**"]),
        ("z_queryable", "demo/mc/q", ["-k", "demo/mc/q"]),
        ("z_liveliness", "demo/mc/token", ["-k", "demo/mc/token"]),
    ] {
        let real = group_declarations(&recorded_on_group(
            &format!("real zenoh-pico {example}"),
            &zenoh_pico_cli_binary(example),
            &args,
        ));
        let wz = group_declarations(&recorded_on_group(
            &format!("{example}.c on wz-capi-pico"),
            &on_wz(example, dir.path()),
            &args,
        ));
        assert!(
            real.iter().any(|d| d.contains(key)),
            "the real {example} declared nothing on {key}: {real:#?}"
        );
        let mut expected = numbered_from(2, &real);
        expected.insert(ASKED_BESIDE.to_owned());
        if numbered_from(1, &wz) != expected {
            differ.push(format!("{example}: real {real:?}, wz {wz:?}"));
        }
    }
    assert!(
        differ.is_empty(),
        "upstream's examples on wz declare on the group otherwise than on the real library and the \
         one Interest wz asks beside:\n{}",
        differ.join("\n")
    );
}

/// With pico's `Z_FEATURE_MULTICAST_DECLARATIONS=1`, upstream's examples put the same
/// declarations and interests on the group on wz's drop-in built with `multicast-declarations`
/// as on the real library built with the switch, numbered from the first: the open-time interest that
/// pulls the members' keyexprs, which wz's asks their subscribers and queryables by as well
/// ([`PULLED_WITH_ASKED`]) (`vendor/zenoh-pico/src/session/interest.c` @
/// `z_result_t _z_interest_pull_resource_from_peers(_z_session_t *zn) {`), a write filter's
/// interest, and each entity's declaration.
///
/// # Control
///
/// The reference must put something on the group for each program, as in the default leg.
// wz-proves: api-compat-pico wz->pico partial
#[test]
#[ignore = "joins a multicast group on the loopback interface; run by run-ci Layer M"]
fn upstream_examples_with_multicast_declarations_declare_on_a_group_as_the_real_library_does() {
    if enter_network("multicast-loopback", &libtest_name!(upstream_examples_with_multicast_declarations_declare_on_a_group_as_the_real_library_does), &[wz_codegen_build::ZENOH_PICO_FIXTURE, wz_integration_tests::common::PicoLibraryForm::stated().fixture()]) == NetworkRun::RanInChild {
        return;
    }
    let dir = tempfile::tempdir().expect("tempdir for the compiled examples");
    let mut differ = Vec::new();
    for (example, key, args) in [
        ("z_sub", "demo/mc/**", ["-k", "demo/mc/**"]),
        ("z_pub", "demo/mc/zp", ["-k", "demo/mc/zp"]),
        ("z_queryable", "demo/mc/q", ["-k", "demo/mc/q"]),
        ("z_liveliness", "demo/mc/token", ["-k", "demo/mc/token"]),
    ] {
        let real = group_declarations(&recorded_on_group(
            &format!("real zenoh-pico {example} (multicast declarations)"),
            &zenoh_pico_mcdecl_cli_binary(example),
            &args,
        ));
        let wz_exe = compile_pico_example_against_wz_capi_in(
            example,
            dir.path(),
            PicoHeaderArm::McastDeclarations,
        )
        .unwrap_or_else(|diag| {
            panic!("{example}.c does not build against wz's mcdecl arm\n{diag}")
        });
        let wz = group_declarations(&recorded_on_group(
            &format!("{example}.c on wz-capi-pico (multicast declarations)"),
            &wz_exe,
            &args,
        ));
        assert!(
            real.iter().any(|d| d.contains(key)),
            "the real {example} declared nothing on {key}: {real:#?}"
        );
        let mut expected = numbered_from(1, &real);
        assert!(
            expected.remove(PULLED),
            "the real {example} pulled no keyexpr of the group: {real:#?}"
        );
        expected.insert(PULLED_WITH_ASKED.to_owned());
        if numbered_from(1, &wz) != expected {
            differ.push(format!("{example}: real {real:?}, wz {wz:?}"));
        }
    }
    assert!(
        differ.is_empty(),
        "upstream's examples on wz declare on the group otherwise than on the real library \
         at Z_FEATURE_MULTICAST_DECLARATIONS=1:\n{}",
        differ.join("\n")
    );
}

/// With pico's `Z_FEATURE_MULTICAST_DECLARATIONS=1`, upstream's `z_pub` puts on the group on
/// wz's drop-in as on the real library once a subscriber is on the group: each put names its key
/// by the declaration the group was told (`vendor/zenoh-pico/src/session/keyexpr.c` @ `#if Z_FEATURE_MULTICAST_DECLARATIONS == 0`).
/// With no subscriber heard of, wz puts the same and the real library nothing (cell
/// `z_publisher_put 0 scene-group-nobody-declared`): its switch makes a multicast transport obey
/// the filter (`vendor/zenoh-pico/src/api/api.c` @
/// `session->_tp._type == _Z_TRANSPORT_MULTICAST_TYPE ||`, compiled only at the default), and a
/// member's declaration lost on the group then costs that member every put with nobody told.
///
/// # Control
///
/// The real `z_pub` with a subscriber on the group must put something, or two empty sets would
/// compare equal for a host that carries nothing.
// wz-proves: api-compat-pico wz->pico partial
#[test]
#[ignore = "joins a multicast group on the loopback interface; run by run-ci Layer M"]
fn upstream_zpub_with_multicast_declarations_puts_on_a_group_as_the_real_library_does() {
    if enter_network(
        "multicast-loopback",
        &libtest_name!(
            upstream_zpub_with_multicast_declarations_puts_on_a_group_as_the_real_library_does
        ),
        &[
            wz_codegen_build::ZENOH_PICO_FIXTURE,
            wz_integration_tests::common::PicoLibraryForm::stated().fixture(),
        ],
    ) == NetworkRun::RanInChild
    {
        return;
    }
    let dir = tempfile::tempdir().expect("tempdir for the compiled example");
    let real_pub = zenoh_pico_mcdecl_cli_binary("z_pub");
    let real_sub = zenoh_pico_mcdecl_cli_binary("z_sub");
    let wz_pub = compile_pico_example_against_wz_capi_in(
        "z_pub",
        dir.path(),
        PicoHeaderArm::McastDeclarations,
    )
    .unwrap_or_else(|diag| panic!("z_pub.c does not build against wz's mcdecl arm\n{diag}"));
    let pub_args: &[&str] = &["-k", "demo/mc/zp"];
    let sub_args: &[&str] = &["-k", "demo/mc/**"];
    let alone =
        |label: &str, exe: &Path| group_puts(&recorded_while_running(&[(label, exe, pub_args)]));
    let heard = |label: &str, exe: &Path| {
        group_puts(&recorded_while_running(&[
            (
                "real zenoh-pico z_sub (multicast declarations)",
                real_sub.as_path(),
                sub_args,
            ),
            (label, exe, pub_args),
        ]))
    };
    let real_alone = alone("real zenoh-pico z_pub (multicast declarations)", &real_pub);
    let wz_alone = alone("z_pub.c on wz-capi-pico (multicast declarations)", &wz_pub);
    let real_heard = heard("real zenoh-pico z_pub (multicast declarations)", &real_pub);
    let wz_heard = heard("z_pub.c on wz-capi-pico (multicast declarations)", &wz_pub);
    assert!(
        !real_heard.is_empty(),
        "the real z_pub put nothing with a subscriber on the group: {real_heard:?}"
    );
    assert_eq!(
        wz_heard, real_heard,
        "z_pub on wz puts on the group otherwise than on the real library at \
         Z_FEATURE_MULTICAST_DECLARATIONS=1 with a subscriber on it"
    );
    each_its_own(
        &[JudgedCell::named(
            "z_publisher_put 0 scene-group-nobody-declared",
        )],
        Answer {
            said: !real_alone.is_empty(),
            own: false,
        },
        Answer {
            said: !wz_alone.is_empty(),
            own: true,
        },
    );
    assert_eq!(
        wz_alone, wz_heard,
        "z_pub on wz puts on the group as it does once a subscriber is on it"
    );
}

/// With pico's `Z_FEATURE_MULTICAST_DECLARATIONS=1`, a publisher's write filter counts each
/// member's subscriber apart: two pico sessions declare their subscribers under the same entity
/// id, and when one leaves, upstream's `z_pub` keeps putting to the one that stays, its filter
/// keying a target by the declaration's id AND its peer (`vendor/zenoh-pico/src/net/filtering.c`
/// @ `_z_filter_target_t target = {.decl_id = msg->id, .peer = (uintptr_t)peer};`). So must
/// `z_pub.c` on wz.
///
/// # Control
///
/// The real `z_pub` first: the subscriber that stays hears it after the other left, so the
/// leg's timing lets a filter that counts members apart stay open.
// wz-proves: api-compat-pico wz->pico partial
#[test]
#[ignore = "joins a multicast group on the loopback interface; run by run-ci Layer M"]
fn a_filtered_zpub_on_wz_keeps_putting_to_the_multicast_member_that_stays() {
    if enter_network(
        "multicast-loopback",
        &libtest_name!(a_filtered_zpub_on_wz_keeps_putting_to_the_multicast_member_that_stays),
        &[
            wz_codegen_build::ZENOH_PICO_FIXTURE,
            wz_integration_tests::common::PicoLibraryForm::stated().fixture(),
        ],
    ) == NetworkRun::RanInChild
    {
        return;
    }
    let dir = tempfile::tempdir().expect("tempdir for the compiled example");
    let wz_pub = compile_pico_example_against_wz_capi_in(
        "z_pub",
        dir.path(),
        PicoHeaderArm::McastDeclarations,
    )
    .unwrap_or_else(|diag| panic!("z_pub.c does not build against wz's mcdecl arm\n{diag}"));
    let real_pub = zenoh_pico_mcdecl_cli_binary("z_pub");
    let real_sub = zenoh_pico_mcdecl_cli_binary("z_sub");
    let mut differ = Vec::new();
    for (label, publisher) in [
        (
            "real zenoh-pico z_pub (multicast declarations)",
            real_pub.as_path(),
        ),
        (
            "z_pub.c on wz-capi-pico (multicast declarations)",
            wz_pub.as_path(),
        ),
    ] {
        if let Err(why) = the_member_that_stays_keeps_hearing(label, publisher, &real_sub) {
            differ.push(format!("{label}: {why}"));
        }
    }
    assert!(
        differ
            .first()
            .is_none_or(|first| !first.starts_with("real")),
        "the control did not hold: {differ:#?}"
    );
    assert!(differ.is_empty(), "{differ:#?}");
}

/// Two real subscribers on the group, then `publisher`; once the second hears it, the first
/// leaves, and the second must go on hearing. `Err` says what was not heard.
///
/// The first leaves on its own, after three samples (`-n 3`), so it undeclares its subscriber
/// and closes its session as upstream's `z_sub.c` does at the end of its loop; a signal would
/// kill it with neither, the example installing no handler.
fn the_member_that_stays_keeps_hearing(
    label: &str,
    publisher: &Path,
    subscriber: &Path,
) -> Result<(), String> {
    const RECEIVED: &str = ">> [Subscriber] Received";
    let sub_args: &[&str] = &["-k", "demo/mc/**"];
    let (mut leaving, mut leaving_out) = spawn_on_group(
        "leaving z_sub",
        subscriber,
        &["-k", "demo/mc/**", "-n", "3"],
    );
    let (mut staying, mut heard) = spawn_on_group("staying z_sub", subscriber, sub_args);
    for out in [&mut leaving_out, &mut heard] {
        wait_for_substring(out, "Press CTRL-C", HEARD_WITHIN)
            .map_err(|printed| format!("a subscriber never declared\n{printed}"))?;
    }
    let (mut publishing, _said) = spawn_on_group(label, publisher, &["-k", "demo/mc/zp"]);
    let outcome = (|| {
        wait_for_substring(&mut heard, RECEIVED, HEARD_WITHIN)
            .map_err(|printed| format!("never heard while both were on the group\n{printed}"))?;
        let left = std::time::Instant::now() + HEARD_WITHIN;
        while leaving.child_mut().try_wait().ok().flatten().is_none() {
            if std::time::Instant::now() >= left {
                return Err(format!(
                    "the leaving subscriber never took its three samples\n{}",
                    read_captured(&mut leaving_out)
                ));
            }
            std::thread::sleep(Duration::from_millis(50));
        }
        let before = read_captured(&mut heard).matches(RECEIVED).count();
        std::thread::sleep(Duration::from_secs(4));
        let after = read_captured(&mut heard).matches(RECEIVED).count();
        if after > before {
            Ok(())
        } else {
            Err(format!(
                "the staying subscriber heard nothing in 4 s after the other left ({before} before)"
            ))
        }
    })();
    graceful_terminate(publishing.child_mut(), Duration::from_secs(5));
    graceful_terminate(staying.child_mut(), Duration::from_secs(5));
    outcome
}

/// A process of `exe` on the cross group, its output captured to a file it shares with the
/// returned reader.
fn spawn_on_group(label: &str, exe: &Path, args: &[&str]) -> (ChildGuard, File) {
    let capture = tempfile::tempfile().expect("a capture file");
    let child = Command::new("stdbuf")
        .args(["-oL", "-eL"])
        .arg(exe)
        .args(["-m", "peer", "-l", CROSS_GROUP])
        .args(args)
        .stdout(Stdio::from(capture.try_clone().expect("dup stdout")))
        .stderr(Stdio::from(capture.try_clone().expect("dup stderr")))
        .spawn()
        .unwrap_or_else(|e| panic!("{label}: cannot start {}: {e}", exe.display()));
    (ChildGuard::wrap(label, child), capture)
}

/// Upstream's example `name`, compiled against wz's drop-in into `dir`.
fn on_wz(name: &str, dir: &Path) -> PathBuf {
    compile_pico_example_against_wz_capi(name, dir)
        .unwrap_or_else(|diag| panic!("{name}.c does not build against wz's drop-in\n{diag}"))
}

/// A subscriber on the group hears a publisher on it: `sub` with `-n 1` exits on its first
/// sample, and its line names the publisher's key and payload.
fn subscriber_hears_publisher(sub: (&str, &Path), publisher: (&str, &Path)) {
    let key = "demo/mc/cross";
    let payload = "FROM-THE-OTHER-LIBRARY";
    let (mut sub_child, mut heard) = spawn_on_group(sub.0, sub.1, &["-k", "demo/mc/**", "-n", "1"]);
    // The publisher starts once the subscriber is declared: a publisher with a write filter
    // asks the group for subscribers once, when it declares, and a subscriber still opening
    // would never hear the question.
    if let Err(printed) = wait_for_substring(&mut heard, "Press CTRL-C", HEARD_WITHIN) {
        graceful_terminate(sub_child.child_mut(), Duration::from_secs(5));
        panic!("{} never declared its subscriber\n{printed}", sub.0);
    }
    let (mut pub_child, mut said) =
        spawn_on_group(publisher.0, publisher.1, &["-k", key, "-v", payload]);
    let outcome = wait_for_substring(&mut heard, payload, HEARD_WITHIN);
    graceful_terminate(pub_child.child_mut(), Duration::from_secs(5));
    graceful_terminate(sub_child.child_mut(), Duration::from_secs(5));
    let printed = outcome.unwrap_or_else(|printed| {
        panic!(
            "{} never heard {} on {CROSS_GROUP}\n--- {} ---\n{printed}\n--- {} ---\n{}",
            sub.0,
            publisher.0,
            sub.0,
            publisher.0,
            read_captured(&mut said)
        )
    });
    assert!(
        printed.contains(&format!(">> [Subscriber] Received ('{key}': '")),
        "{} heard the payload on another key\n{printed}",
        sub.0
    );
}

/// A subscriber answers a member's interest: the real `z_pub` built with
/// `Z_FEATURE_MULTICAST_DECLARATIONS=1` asks the group for subscribers on its key, and its write
/// filter lets a put out only once one is declared to it. A pico subscriber at the DEFAULT
/// switch answers, because pico answers an interest on a multicast transport whatever the
/// switch (`vendor/zenoh-pico/src/session/interest.c` @
/// `// Push a join in case it's a new node`), and so must upstream's `z_sub.c` on wz.
///
/// # Control
///
/// The real default `z_sub` first: it hears the filtered publisher, so the publisher's filter
/// does open on an answer this host can carry.
// wz-proves: api-compat-pico pico->wz partial
#[test]
#[ignore = "joins a multicast group on the loopback interface; run by run-ci Layer M"]
fn a_subscriber_on_wz_answers_the_multicast_interest_of_a_filtered_real_pico_zpub() {
    if enter_network(
        "multicast-loopback",
        &libtest_name!(
            a_subscriber_on_wz_answers_the_multicast_interest_of_a_filtered_real_pico_zpub
        ),
        &[
            wz_codegen_build::ZENOH_PICO_FIXTURE,
            wz_integration_tests::common::PicoLibraryForm::stated().fixture(),
        ],
    ) == NetworkRun::RanInChild
    {
        return;
    }
    let dir = tempfile::tempdir().expect("tempdir for the compiled example");
    let filtered = zenoh_pico_mcdecl_cli_binary("z_pub");
    let wz_sub = on_wz("z_sub", dir.path());
    subscriber_hears_publisher(
        ("real zenoh-pico z_sub", &zenoh_pico_cli_binary("z_sub")),
        ("real zenoh-pico z_pub (multicast declarations)", &filtered),
    );
    subscriber_hears_publisher(
        ("z_sub.c on wz-capi-pico", &wz_sub),
        ("real zenoh-pico z_pub (multicast declarations)", &filtered),
    );
}

/// The real zenoh-pico `z_pub` on the group is heard by upstream's `z_sub.c` on wz.
// wz-proves: api-compat-pico pico->wz partial
#[test]
#[ignore = "joins a multicast group on the loopback interface; run by run-ci Layer M"]
fn upstream_zsub_on_wz_hears_the_real_pico_zpub_on_a_multicast_group() {
    if enter_network(
        "multicast-loopback",
        &libtest_name!(upstream_zsub_on_wz_hears_the_real_pico_zpub_on_a_multicast_group),
        &[
            wz_codegen_build::ZENOH_PICO_FIXTURE,
            wz_integration_tests::common::PicoLibraryForm::stated().fixture(),
        ],
    ) == NetworkRun::RanInChild
    {
        return;
    }
    let dir = tempfile::tempdir().expect("tempdir for the compiled example");
    subscriber_hears_publisher(
        ("z_sub.c on wz-capi-pico", &on_wz("z_sub", dir.path())),
        ("real zenoh-pico z_pub", &zenoh_pico_cli_binary("z_pub")),
    );
}

/// Upstream's `z_pub.c` on wz on the group is heard by the real zenoh-pico `z_sub`.
// wz-proves: api-compat-pico wz->pico partial
#[test]
#[ignore = "joins a multicast group on the loopback interface; run by run-ci Layer M"]
fn the_real_pico_zsub_hears_upstream_zpub_on_wz_on_a_multicast_group() {
    if enter_network(
        "multicast-loopback",
        &libtest_name!(the_real_pico_zsub_hears_upstream_zpub_on_wz_on_a_multicast_group),
        &[
            wz_codegen_build::ZENOH_PICO_FIXTURE,
            wz_integration_tests::common::PicoLibraryForm::stated().fixture(),
        ],
    ) == NetworkRun::RanInChild
    {
        return;
    }
    let dir = tempfile::tempdir().expect("tempdir for the compiled example");
    subscriber_hears_publisher(
        ("real zenoh-pico z_sub", &zenoh_pico_cli_binary("z_sub")),
        ("z_pub.c on wz-capi-pico", &on_wz("z_pub", dir.path())),
    );
}

/// Every `transport{...}` and `link{...}` line `z_info` printed, from its listing and from
/// its events alike: a member already admitted when the listing ran is reported there, one
/// admitted after it by an event, and the two print the same line.
fn reported_lines(printed: &str) -> std::collections::BTreeSet<String> {
    printed
        .lines()
        .map(str::trim)
        .filter(|line| line.starts_with("transport{") || line.starts_with("link{"))
        .map(str::to_owned)
        .collect()
}

/// Run `z_info` (`exe`) on the group until it has reported a multicast transport and a
/// link, and return every such line it printed.
fn zinfo_reports(label: &str, exe: &Path) -> std::collections::BTreeSet<String> {
    let (mut child, mut printed) = spawn_on_group(label, exe, &[]);
    let deadline = std::time::Instant::now() + HEARD_WITHIN;
    let lines = loop {
        let lines = reported_lines(&read_captured(&mut printed));
        let has_member = lines
            .iter()
            .any(|l| l.starts_with("transport{") && l.contains("is_multicast=true"));
        let has_link = lines.iter().any(|l| l.starts_with("link{"));
        if has_member && has_link {
            break lines;
        }
        if std::time::Instant::now() >= deadline {
            graceful_terminate(child.child_mut(), Duration::from_secs(5));
            panic!(
                "{label} reported no member of {CROSS_GROUP} with its link\n{}",
                read_captured(&mut printed)
            );
        }
        std::thread::sleep(Duration::from_millis(100));
    };
    graceful_terminate(child.child_mut(), Duration::from_secs(5));
    lines
}

/// Upstream's `z_info.c` reports a real pico member of the group, once on the real library
/// and once on wz's, and wz's report is the real one, line for line: the member's zid and
/// role, `is_multicast=true`, and its link to the member's address with the UDP multicast link's
/// MTU and flags. The link starts at the joined endpoint on both, which wz writes with the `#` an
/// open reads it back by and names as the link's group, where zenoh-pico leaves out the one (cell
/// `z_link_src 0 scene-group-member`) and names no group (cell
/// `z_link_group 0 scene-group-member`).
///
/// # Control
///
/// Labelling a member's link `src` with this node's own locator (wz-capi-pico's `link_of`
/// reading `src` whatever its group) reds wz's answer in the two cells.
// wz-proves: api-compat-pico pico->wz partial
#[test]
#[ignore = "joins a multicast group on the loopback interface; run by run-ci Layer M"]
fn upstream_zinfo_on_wz_reports_a_multicast_group_member_as_the_real_library_does() {
    if enter_network(
        "multicast-loopback",
        &libtest_name!(
            upstream_zinfo_on_wz_reports_a_multicast_group_member_as_the_real_library_does
        ),
        &[
            wz_codegen_build::ZENOH_PICO_FIXTURE,
            wz_integration_tests::common::PicoLibraryForm::stated().fixture(),
        ],
    ) == NetworkRun::RanInChild
    {
        return;
    }
    let dir = tempfile::tempdir().expect("tempdir for the compiled example");
    let (mut member, _member_out) = spawn_on_group(
        "real zenoh-pico z_pub (the member)",
        &zenoh_pico_cli_binary("z_pub"),
        &["-k", "demo/mc/info", "-v", "member"],
    );
    let real = zinfo_reports("real zenoh-pico z_info", &zenoh_pico_cli_binary("z_info"));
    let wz = zinfo_reports("z_info.c on wz-capi-pico", &on_wz("z_info", dir.path()));
    graceful_terminate(member.child_mut(), Duration::from_secs(5));
    let ((wz, wz_ends), (real, real_ends)) = (member_ends_apart(&wz), member_ends_apart(&real));
    assert_eq!(
        wz, real,
        "z_info.c on wz reports the group's member otherwise than on the real library"
    );
    each_its_own(
        &[
            JudgedCell::named("z_link_src 0 scene-group-member"),
            JudgedCell::named("z_link_group 0 scene-group-member"),
        ],
        Answer {
            said: real_ends,
            own: BTreeSet::from([MemberEnds::of(&CROSS_GROUP.replacen('#', "", 1), "")]),
        },
        Answer {
            said: wz_ends,
            own: BTreeSet::from([MemberEnds::of(CROSS_GROUP, CROSS_GROUP)]),
        },
    );
}

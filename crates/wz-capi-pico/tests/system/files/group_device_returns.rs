// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! A member of a group whose endpoint names a network device, over the host's own sockets and
//! driven through the exported symbols, while that device goes and comes back holding another
//! address, keeps its name and loses its address for another, or hands its name to another device,
//! gone itself or there still:
//! the member is in the group by what the name holds now, as zenoh-pico's is, which reads the
//! device's address again each time it opens the group
//! (`vendor/zenoh-pico/src/link/transport/udp/udp_multicast_posix.c` @
//! `unsigned int addrlen = __get_ip_from_iface(iface, rep._iptcp->ai_family, &lsockaddr);`).
//!
//! Two sessions of one process are the group: what one puts the host hands the other, both on the
//! device the endpoint names.

use std::collections::BTreeSet;
use std::ffi::{c_void, CStr};
use std::process::Command;
use std::sync::Mutex;

use wz_capi_pico::{
    z_bytes_copy_from_str, z_bytes_move, z_bytes_to_slice, z_close, z_closure_sample,
    z_closure_sample_move, z_config_default, z_config_loan_mut, z_config_move,
    z_declare_subscriber, z_loaned_sample_t, z_open, z_owned_config_t, z_owned_session_t,
    z_owned_slice_t, z_owned_subscriber_t, z_put, z_sample_payload, z_session_drop, z_session_loan,
    z_session_loan_mut, z_session_move, z_slice_data, z_slice_drop, z_slice_len, z_slice_loan,
    z_slice_move, z_subscriber_move, z_undeclare_subscriber, z_view_keyexpr_from_str,
    z_view_keyexpr_loan, z_view_keyexpr_t, zp_config_insert, ZResult, Z_CONFIG_LISTEN_KEY,
    Z_CONFIG_MODE_KEY, Z_OK,
};
use wz_codegen_build::{enter_network, libtest_name, NetworkRun};
use wz_host_test_support::stall;

/// The key the member puts on and the other subscribes to.
const KEY: &CStr = c"demo/group-device-returns";

/// The payloads a subscriber heard. It outlives the session it is lent to.
type Heard = Mutex<BTreeSet<Vec<u8>>>;

unsafe extern "C" fn on_sample(sample: *const z_loaned_sample_t, context: *mut c_void) {
    let heard = &*context.cast_const().cast::<Heard>();
    let mut slice: z_owned_slice_t = std::mem::zeroed();
    if z_bytes_to_slice(z_sample_payload(sample), &mut slice) == Z_OK {
        let loaned = z_slice_loan(&slice);
        let (data, len) = (z_slice_data(loaned), z_slice_len(loaned));
        if let (false, Ok(mut heard)) = (data.is_null(), heard.lock()) {
            heard.insert(std::slice::from_raw_parts(data, len).to_vec());
        }
        z_slice_drop(z_slice_move(&mut slice));
    }
}

/// Run `ip` with `line`'s words in the network the test entered.
fn ip(line: &str) {
    let done = Command::new("ip")
        .args(line.split_whitespace())
        .output()
        .expect("run ip");
    assert!(
        done.status.success(),
        "ip {line}: {}",
        String::from_utf8_lossy(&done.stderr)
    );
}

/// Make the device `name` that carries multicast and holds `addresses`.
fn device(name: &str, addresses: &[&str]) {
    making(name, addresses).iter().for_each(|line| ip(line));
}

/// The words of `ip` that make that device ([`device`]).
fn making(name: &str, addresses: &[&str]) -> Vec<String> {
    let mut lines = vec![
        format!("link add {name} type dummy"),
        // No address but the test's own.
        format!("link set {name} addrgenmode none"),
        format!("link set {name} multicast on"),
    ];
    lines.extend(addresses.iter().map(|address| holding(name, address)));
    lines.push(format!("link set {name} up"));
    lines
}

/// Give the device `name` `address`, usable at once.
fn hold(name: &str, address: &str) {
    ip(&holding(name, address));
}

/// The words of `ip` that give it ([`hold`]).
fn holding(name: &str, address: &str) -> String {
    let no_wait = if address.contains(':') { " nodad" } else { "" };
    format!("addr add {address} dev {name}{no_wait}")
}

/// A view of [`KEY`].
unsafe fn key() -> z_view_keyexpr_t {
    let mut view: z_view_keyexpr_t = std::mem::zeroed();
    assert_eq!(z_view_keyexpr_from_str(&mut view, KEY.as_ptr()), Z_OK);
    view
}

/// The config of a peer in the group `endpoint` names that states `policies`, each a policy and its
/// value.
unsafe fn config_of(endpoint: &CStr, policies: &[(&CStr, &CStr)]) -> z_owned_config_t {
    let mut cfg: z_owned_config_t = std::mem::zeroed();
    assert_eq!(z_config_default(&mut cfg), Z_OK);
    for (at, value) in [
        (Z_CONFIG_MODE_KEY, c"peer"),
        (Z_CONFIG_LISTEN_KEY, endpoint),
    ] {
        let stated = zp_config_insert(z_config_loan_mut(&mut cfg), at, value.as_ptr());
        assert_eq!(stated, Z_OK, "{value:?}");
    }
    #[cfg(feature = "config-policy")]
    for (policy, value) in policies {
        let stated = wz_capi_pico::config_policy::zext_config_set_policy(
            z_config_loan_mut(&mut cfg),
            policy.as_ptr(),
            value.as_ptr(),
        );
        assert_eq!(stated, Z_OK, "the build's domain holds {policy:?}");
    }
    #[cfg(not(feature = "config-policy"))]
    assert!(policies.is_empty(), "a build whose config states none");
    cfg
}

/// A peer in the group `endpoint` names, and what it hears on [`KEY`].
struct Member {
    session: z_owned_session_t,
    subscriber: z_owned_subscriber_t,
    heard: Box<Heard>,
}

/// Whether the threads of the process read a session's links beside each other, as the scenes are
/// run: one at a time as zenoh-pico's session is, and beside each other where the build can.
const READS_BESIDE: &[bool] = if cfg!(all(feature = "config-policy", feature = "concurrent-reads"))
{
    &[false, true]
} else {
    &[false]
};

impl Member {
    fn of(endpoint: &CStr) -> Self {
        Self::reading(endpoint, false)
    }

    /// [`Self::of`], its links read `beside` each other or not ([`READS_BESIDE`]).
    fn reading(endpoint: &CStr, beside: bool) -> Self {
        let on = [(c"concurrent-reads", c"on")];
        Self::stating(endpoint, if beside { &on } else { &[] })
    }

    /// [`Self::of`], its config stating `policies`, each a policy and its value.
    fn stating(endpoint: &CStr, policies: &[(&CStr, &CStr)]) -> Self {
        // SAFETY: the config is made here and handed on by move.
        Self::opened(endpoint, unsafe { config_of(endpoint, policies) })
    }

    /// [`Self::reading`], beaconing once an hour: within a test it sends nothing of its own accord
    /// but the JOIN it opens with.
    #[cfg(feature = "link-settings")]
    fn silent(endpoint: &CStr, beside: bool) -> Self {
        use wz_capi_pico::link_settings::{
            zext_config_set_link_settings, zext_link_settings_default, zext_link_settings_t,
        };

        const HOUR_MS: u32 = 3_600_000;
        // SAFETY: a zeroed struct the library fills, and the config made here, live for the calls.
        unsafe {
            let on = [(c"concurrent-reads", c"on")];
            let mut cfg = config_of(endpoint, if beside { &on } else { &[] });
            let mut settings: zext_link_settings_t = std::mem::zeroed();
            settings.struct_size = std::mem::size_of::<zext_link_settings_t>();
            zext_link_settings_default(&mut settings);
            settings.join_interval_ms = HOUR_MS;
            settings.lease_ms = 4 * HOUR_MS;
            let stated = zext_config_set_link_settings(
                z_config_loan_mut(&mut cfg),
                endpoint.as_ptr(),
                &settings,
            );
            assert_eq!(stated, Z_OK, "a group states its own beacon and lease");
            Self::opened(endpoint, cfg)
        }
    }

    /// A peer of `cfg`, whose group `endpoint` names.
    fn opened(endpoint: &CStr, mut cfg: z_owned_config_t) -> Self {
        // SAFETY: every value is made here or handed in, and handed on by move, and what the closure
        // is lent outlives the subscriber (`Drop`).
        unsafe {
            let mut session: z_owned_session_t = std::mem::zeroed();
            assert_eq!(
                z_open(&mut session, z_config_move(&mut cfg), std::ptr::null()),
                Z_OK,
                "a member of {endpoint:?} opens"
            );
            let heard = Box::<Heard>::default();
            let mut closure = std::mem::zeroed();
            let context = std::ptr::from_ref::<Heard>(&heard).cast_mut().cast();
            assert_eq!(
                z_closure_sample(&mut closure, Some(on_sample), None, context),
                Z_OK
            );
            let mut subscriber: z_owned_subscriber_t = std::mem::zeroed();
            assert_eq!(
                z_declare_subscriber(
                    z_session_loan(&session),
                    &mut subscriber,
                    z_view_keyexpr_loan(&key()),
                    z_closure_sample_move(&mut closure),
                    std::ptr::null(),
                ),
                Z_OK
            );
            Self {
                session,
                subscriber,
                heard,
            }
        }
    }

    /// What a put of `says` on [`KEY`] answers.
    fn puts(&self, says: &CStr) -> ZResult {
        // SAFETY: the payload is a local moved in, and the session and the key stand for the calls.
        unsafe {
            let mut payload = std::mem::zeroed();
            assert_eq!(z_bytes_copy_from_str(&mut payload, says.as_ptr()), Z_OK);
            z_put(
                z_session_loan(&self.session),
                z_view_keyexpr_loan(&key()),
                z_bytes_move(&mut payload),
                std::ptr::null(),
            )
        }
    }

    fn heard(&self, says: &CStr) -> bool {
        self.heard.lock().unwrap().contains(says.to_bytes())
    }
}

impl Drop for Member {
    fn drop(&mut self) {
        // SAFETY: the subscriber and the session this owns, each let go of once.
        unsafe {
            z_undeclare_subscriber(z_subscriber_move(&mut self.subscriber));
            z_close(z_session_loan_mut(&mut self.session), std::ptr::null());
            z_session_drop(z_session_move(&mut self.session));
        }
    }
}

/// Each of `pair` hears a put of the other that says `says`, made until it does.
fn hear_each_other(pair: &[Member; 2], says: &CStr, when: &str) {
    stall::until(format_args!("both members to be heard {when}"), || {
        if pair.iter().all(|member| member.heard(says)) {
            return true;
        }
        for member in pair {
            member.puts(says);
        }
        false
    });
}

/// Name the device `from` `to`: as it runs, or down and up again on a kernel that names one only
/// while it is down.
fn rename(from: &str, to: &str) {
    let live = Command::new("ip")
        .args(["link", "set", from, "name", to])
        .output()
        .expect("run ip");
    if !live.status.success() {
        ip(&format!("link set {from} down"));
        ip(&format!("link set {from} name {to}"));
        ip(&format!("link set {to} up"));
    }
}

/// Both members put until the host refuses each a put, so each has met the device's absence.
fn meet_the_absence(pair: &[Member; 2]) {
    stall::until("a put of each member to be refused", || {
        pair.iter().all(|member| member.puts(c"away") != Z_OK)
    });
}

/// Two members of the group `endpoint` names on `wzmove0`, which holds `first`, hear each other
/// again each time the device was gone and came back holding one of `then`; and first where it is
/// back at `first` before either put anything, so that no send met an address the host lacks.
fn follow(endpoint: &CStr, first: &str, then: &[(&str, &CStr)]) {
    for &beside in READS_BESIDE {
        follow_reading(endpoint, first, then, beside);
    }
}

/// [`follow`], the members' links read `beside` each other or not.
fn follow_reading(endpoint: &CStr, first: &str, then: &[(&str, &CStr)], beside: bool) {
    device("wzmove0", &[first]);
    let pair = [
        Member::reading(endpoint, beside),
        Member::reading(endpoint, beside),
    ];
    hear_each_other(&pair, c"before", "on the device as it was");
    ip("link del wzmove0");
    device("wzmove0", &[first]);
    hear_each_other(&pair, c"unmet", "on a device made again unseen");
    for (address, says) in then {
        ip("link del wzmove0");
        meet_the_absence(&pair);
        device("wzmove0", &[address]);
        hear_each_other(&pair, says, &format!("on the device back at {address}"));
    }
    drop(pair);
    ip("link del wzmove0");
}

/// A group on the device an endpoint names is heard again on that name's device once it comes back
/// with another address, IPv4 or IPv6, and with the address it had. Turned red by a refused send
/// that asks nothing of the interface it was to leave by (`GroupPump::look_at_interface`), which
/// waits for the address to come back, and by an answer that tells the device made again from the
/// one before by its name and address alone (`wz_runtime_posix::interfaces::standing`).
#[test]
#[ignore = "builds a network of its own (Layer M runs it)"]
fn a_member_follows_its_device_to_another_address() {
    let _program = crate::programs::admit();
    if enter_network(
        "multicast-loopback",
        &libtest_name!(a_member_follows_its_device_to_another_address),
        &[],
    ) == NetworkRun::RanInChild
    {
        return;
    }
    follow(
        c"udp/239.255.77.81:7447#iface=wzmove0",
        "10.251.31.1/24",
        &[
            ("10.251.31.1/24", c"with the same address"),
            ("10.251.31.2/24", c"with another address"),
        ],
    );
    follow(
        c"udp/[ff05::4d51]:7447#iface=wzmove0",
        "fd00:77:81::1/64",
        &[
            ("fd00:77:81::1/64", c"with the same address"),
            ("fd00:77:81::2/64", c"with another address"),
        ],
    );
}

/// A member that sends nothing hears its group again on a device made again: the host's notice of
/// the device tells it, and not the beacon it would send an hour later. The device comes back with
/// the address it had, with another, and in place of one that stands. Turned red by a member that
/// asks what became of its device at its beacon and at its refused sends alone
/// (`GroupReceive::interfaces_changed`).
#[cfg(feature = "link-settings")]
#[test]
#[ignore = "builds a network of its own (Layer M runs it)"]
fn a_member_that_sends_nothing_hears_its_group_on_a_device_made_again() {
    let _program = crate::programs::admit();
    if enter_network(
        "multicast-loopback",
        &libtest_name!(a_member_that_sends_nothing_hears_its_group_on_a_device_made_again),
        &[],
    ) == NetworkRun::RanInChild
    {
        return;
    }
    for (endpoint, addresses) in [
        (
            c"udp/239.255.77.88:7447#iface=wzmove0",
            ["10.251.41.1/24", "10.251.41.2/24"],
        ),
        (
            c"udp/[ff05::4d58]:7447#iface=wzmove0",
            ["fd00:77:8b::1/64", "fd00:77:8b::2/64"],
        ),
    ] {
        for &beside in READS_BESIDE {
            device("wzmove0", &addresses[..1]);
            let (listens, puts) = (Member::silent(endpoint, beside), Member::of(endpoint));
            let hears = |says: &CStr, when: &str| {
                stall::until(format_args!("the silent member to hear {when}"), || {
                    listens.heard(says) || {
                        puts.puts(says);
                        false
                    }
                });
            };
            hears(c"before", "on the device as it was");
            for (address, says) in addresses.iter().zip([c"same", c"another"]) {
                ip("link del wzmove0");
                device("wzmove0", &[address]);
                hears(says, &format!("on the device made again at {address}"));
            }
            drop((listens, puts));
            ip("link del wzmove0");
        }
    }
}

/// What a host that refuses some of its calls is made of, for a test that runs in a process of its
/// own (`enter_network`).
#[cfg(target_os = "linux")]
mod refusing {
    use std::sync::mpsc;
    use std::thread::JoinHandle;

    /// A thread started before anything is refused, whose `ip` is therefore refused nothing: what a
    /// thread refuses itself is refused to those it starts from then on, and to no other.
    pub(super) struct Hand {
        lines: Option<mpsc::Sender<Vec<String>>>,
        ran: mpsc::Receiver<()>,
        thread: Option<JoinHandle<()>>,
    }

    impl Hand {
        pub(super) fn of() -> Self {
            let (lines, asked) = mpsc::channel::<Vec<String>>();
            let (runs, ran) = mpsc::channel();
            let thread = std::thread::spawn(move || {
                for lines in asked {
                    lines.iter().for_each(|line| super::ip(line));
                    runs.send(()).expect("the hand is held");
                }
            });
            Self {
                lines: Some(lines),
                ran,
                thread: Some(thread),
            }
        }

        /// Run `ip` with each of `lines` as its words.
        pub(super) fn ip(&mut self, lines: &[String]) {
            let asks = self.lines.as_ref().expect("the hand is held");
            // One that failed says why itself, and ends both channels.
            asks.send(lines.to_vec()).expect("every `ip` before ran");
            self.ran.recv().expect("every `ip` ran");
        }
    }

    impl Drop for Hand {
        fn drop(&mut self) {
            // The thread ends with what it is asked by.
            self.lines = None;
            if let Some(thread) = self.thread.take() {
                let _ = thread.join();
            }
        }
    }

    /// Have the kernel answer `EPERM` to the system call `call` of this thread and of each it starts
    /// from now on, where its first argument is `first` if one is stated.
    pub(super) fn refuse(call: libc::c_long, first: Option<libc::c_int>) {
        let step = |code: u32, unless: u8, k: u32| libc::sock_filter {
            code: code as u16,
            jt: 0,
            jf: unless,
            k,
        };
        let load = libc::BPF_LD | libc::BPF_W | libc::BPF_ABS;
        let equal = libc::BPF_JMP | libc::BPF_JEQ | libc::BPF_K;
        let answer = libc::BPF_RET | libc::BPF_K;
        // `struct seccomp_data`: the call's number, then at 16 its arguments, 64 bits each.
        let argument = 16 + if cfg!(target_endian = "big") { 4 } else { 0 };
        let mut program = vec![step(load, 0, 0)];
        match first {
            Some(first) => program.extend([
                step(equal, 3, call as u32),
                step(load, 0, argument),
                step(equal, 1, first as u32),
            ]),
            None => program.push(step(equal, 1, call as u32)),
        }
        program.push(step(
            answer,
            0,
            libc::SECCOMP_RET_ERRNO | libc::EPERM as u32,
        ));
        program.push(step(answer, 0, libc::SECCOMP_RET_ALLOW));
        let filter = libc::sock_fprog {
            len: program.len() as u16,
            filter: program.as_mut_ptr(),
        };
        // SAFETY: two calls of plain values and of a filter that is live for the call, which copies
        // it.
        let taken = unsafe {
            libc::prctl(libc::PR_SET_NO_NEW_PRIVS, 1, 0, 0, 0) == 0
                && libc::prctl(
                    libc::PR_SET_SECCOMP,
                    libc::SECCOMP_MODE_FILTER,
                    std::ptr::from_ref(&filter),
                ) == 0
        };
        assert!(taken, "the kernel takes a filter of a thread's own calls");
    }
}

/// The warnings the library's log handed on that say the host gives no notice of its interfaces.
#[cfg(all(target_os = "linux", feature = "log-sink"))]
static NO_NOTICE: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);

#[cfg(all(target_os = "linux", feature = "log-sink"))]
unsafe extern "C" fn on_record(
    _context: *mut c_void,
    record: *const wz_capi_pico::log_sink::zext_log_record_t,
) {
    let message = CStr::from_ptr((*record).message).to_string_lossy();
    if message.contains("no notice of its interfaces") {
        NO_NOTICE.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
    }
}

/// A host that refuses the descriptor its notices are waited for by has its groups open and heard, and
/// a member that only listens hears again on a device made again, at its own next beacon; the log
/// says once in the process that no notice is given. Turned red by a link that is refused with its
/// notices, and by a wait on notices that were refused (`Notices::beside`).
#[cfg(target_os = "linux")]
#[test]
#[ignore = "builds a network of its own (Layer M runs it)"]
fn a_group_goes_on_where_the_host_refuses_its_notices() {
    let _program = crate::programs::admit();
    if enter_network(
        "multicast-loopback",
        &libtest_name!(a_group_goes_on_where_the_host_refuses_its_notices),
        &[],
    ) == NetworkRun::RanInChild
    {
        return;
    }
    goes_on_without(libc::SYS_epoll_create1);
}

/// A process refused every routing socket finds no device by its name, so a group on one is not
/// opened, and the open says which: no link, and not a group that hears nothing. Turned red by an
/// open that goes on without the device its endpoint names.
#[cfg(target_os = "linux")]
#[test]
#[ignore = "builds a network of its own (Layer M runs it)"]
fn a_group_on_a_device_the_host_does_not_list_is_not_opened() {
    let _program = crate::programs::admit();
    if enter_network(
        "multicast-loopback",
        &libtest_name!(a_group_on_a_device_the_host_does_not_list_is_not_opened),
        &[],
    ) == NetworkRun::RanInChild
    {
        return;
    }
    device("wzmove0", &["10.251.43.1/24"]);
    let endpoint = c"udp/239.255.77.90:7447#iface=wzmove0";
    drop(Member::of(endpoint));
    refusing::refuse(libc::SYS_socket, Some(libc::AF_NETLINK));
    // SAFETY: every value is made here and handed on by move, and the drop of a session no open
    // made is none.
    let answer = unsafe {
        let mut session: z_owned_session_t = std::mem::zeroed();
        let mut cfg = config_of(endpoint, &[]);
        let answer = z_open(&mut session, z_config_move(&mut cfg), std::ptr::null());
        z_session_drop(z_session_move(&mut session));
        answer
    };
    assert_eq!(answer, wz_capi_pico::result::Z_ERR_TRANSPORT_OPEN_FAILED);
}

/// Two members of a group in a process refused the system call `call` ([`refusing::refuse`]): one
/// that only listens hears the other, and again on the device made again.
#[cfg(target_os = "linux")]
fn goes_on_without(call: libc::c_long) {
    const ENDPOINT: &CStr = c"udp/239.255.77.89:7447#iface=wzmove0";
    const ADDRESS: &str = "10.251.42.1/24";
    #[cfg(feature = "log-sink")]
    {
        let sink = wz_capi_pico::log_sink::zext_log_sink_t {
            struct_size: std::mem::size_of::<wz_capi_pico::log_sink::zext_log_sink_t>(),
            context: std::ptr::null_mut(),
            write: Some(on_record),
            drop: None,
        };
        // SAFETY: a whole table of a call that may run on any thread.
        let set = unsafe { wz_capi_pico::log_sink::zext_log_set_callback(&sink) };
        assert_eq!(set, Z_OK);
    }
    let mut hand = refusing::Hand::of();
    refusing::refuse(call, None);
    let gone = [String::from("link del wzmove0")];
    hand.ip(&making("wzmove0", &[ADDRESS]));
    let (listens, puts) = (Member::of(ENDPOINT), Member::of(ENDPOINT));
    let hears = |says: &CStr, when: &str| {
        stall::until(format_args!("the listening member to hear {when}"), || {
            listens.heard(says) || {
                puts.puts(says);
                false
            }
        });
    };
    hears(c"before", "on the device as it was");
    hand.ip(&gone);
    hand.ip(&making("wzmove0", &[ADDRESS]));
    hears(c"after", "on the device made again");
    #[cfg(feature = "log-sink")]
    {
        wz_session_core::diag::flush();
        let said = NO_NOTICE.load(std::sync::atomic::Ordering::SeqCst);
        assert_eq!(said, 1, "said once in the process, not once a link");
    }
}

/// A group on a device that stays while its address goes: the member sends from the address the
/// device holds then, one it held already or one given to it after, and is heard. Turned red as
/// the test above.
#[test]
#[ignore = "builds a network of its own (Layer M runs it)"]
fn a_member_follows_its_device_past_an_address_taken_from_it() {
    let _program = crate::programs::admit();
    if enter_network(
        "multicast-loopback",
        &libtest_name!(a_member_follows_its_device_past_an_address_taken_from_it),
        &[],
    ) == NetworkRun::RanInChild
    {
        return;
    }
    let endpoint = c"udp/239.255.77.82:7447#iface=wzmove0";
    device("wzmove0", &["10.251.32.1/24", "10.251.33.1/24"]);
    let pair = [Member::of(endpoint), Member::of(endpoint)];
    hear_each_other(&pair, c"before", "from the first address");
    ip("addr del 10.251.32.1/24 dev wzmove0");
    hear_each_other(&pair, c"from the second", "from the second address");
    ip("addr del 10.251.33.1/24 dev wzmove0");
    meet_the_absence(&pair);
    hold("wzmove0", "10.251.34.1/24");
    hear_each_other(&pair, c"from a third", "from an address given to it after");
    drop(pair);

    // An IPv6 send names no address the host must hold, so the kernel refuses none here.
    hold("wzmove0", "fd00:77:82::1/64");
    let endpoint = c"udp/[ff05::4d52]:7447#iface=wzmove0";
    let pair = [Member::of(endpoint), Member::of(endpoint)];
    hear_each_other(&pair, c"before", "from the first IPv6 address");
    ip("addr del fd00:77:82::1/64 dev wzmove0");
    hold("wzmove0", "fd00:77:82::2/64");
    hear_each_other(
        &pair,
        c"after",
        "past an IPv6 address taken from the device",
    );
}

/// A group whose endpoint's name goes to a device that was there all along, the one it named gone:
/// the members are heard on the device of that name. Turned red as the first test here.
#[test]
#[ignore = "builds a network of its own (Layer M runs it)"]
fn a_member_follows_its_devices_name_to_another_device() {
    let _program = crate::programs::admit();
    if enter_network(
        "multicast-loopback",
        &libtest_name!(a_member_follows_its_devices_name_to_another_device),
        &[],
    ) == NetworkRun::RanInChild
    {
        return;
    }
    for (endpoint, first, other) in [
        (
            c"udp/239.255.77.83:7447#iface=wzmove0",
            "10.251.35.1/24",
            "10.251.36.1/24",
        ),
        (
            c"udp/[ff05::4d53]:7447#iface=wzmove0",
            "fd00:77:83::1/64",
            "fd00:77:84::1/64",
        ),
    ] {
        device("wzother0", &[]);
        device("wzmove0", &[first]);
        let pair = [Member::of(endpoint), Member::of(endpoint)];
        hear_each_other(&pair, c"before", "on the first device of the name");
        ip("link del wzmove0");
        meet_the_absence(&pair);
        ip("link set wzother0 down");
        ip("link set wzother0 name wzmove0");
        ip("link set wzmove0 up");
        hold("wzmove0", other);
        hear_each_other(&pair, c"after", "on the other device of the name");
        drop(pair);
        ip("link del wzmove0");
    }
}

/// A group whose endpoint's name goes to another device while the one it named stays up under
/// another name, holding its address: a member that opens on the name's device after it hears the
/// two that were there, and they hear it. No send of theirs is refused, so nothing but the name
/// says it. Turned red by a member that does not ask for the name again at its beacon
/// (`GroupPump::look_at_interface`), or that asks for the address alone
/// (`wz_runtime_posix::interfaces::standing`).
#[test]
#[ignore = "builds a network of its own (Layer M runs it)"]
fn a_member_follows_its_devices_name_past_a_device_that_stays() {
    let _program = crate::programs::admit();
    if enter_network(
        "multicast-loopback",
        &libtest_name!(a_member_follows_its_devices_name_past_a_device_that_stays),
        &[],
    ) == NetworkRun::RanInChild
    {
        return;
    }
    for (endpoint, first, other) in [
        (
            c"udp/239.255.77.84:7447#iface=wzmove0",
            "10.251.37.1/24",
            "10.251.38.1/24",
        ),
        (
            c"udp/[ff05::4d54]:7447#iface=wzmove0",
            "fd00:77:85::1/64",
            "fd00:77:86::1/64",
        ),
    ] {
        device("wzmove0", &[first]);
        device("wzother0", &[other]);
        let pair = [Member::of(endpoint), Member::of(endpoint)];
        hear_each_other(&pair, c"before", "on the first device of the name");
        rename("wzmove0", "wzold0");
        rename("wzother0", "wzmove0");
        let late = Member::of(endpoint);
        let says = [c"from the first", c"from the second"];
        stall::until("the members to meet on the name's device", || {
            if says.iter().all(|says| late.heard(says))
                && pair.iter().all(|member| member.heard(c"from the late"))
            {
                return true;
            }
            for (member, says) in pair.iter().zip(says) {
                member.puts(says);
            }
            late.puts(c"from the late");
            false
        });
        drop((pair, late));
        ip("link del wzmove0");
        ip("link del wzold0");
    }
}

/// The liveliness of the group's members as one of them is told it.
#[cfg(feature = "liveliness")]
struct Alive {
    token: wz_capi_pico::liveliness::z_owned_liveliness_token_t,
    watch: z_owned_subscriber_t,
    /// How many tokens the member was told of, and how many it was told are gone.
    told: Box<Mutex<(usize, usize)>>,
}

#[cfg(feature = "liveliness")]
unsafe extern "C" fn on_token(sample: *const z_loaned_sample_t, context: *mut c_void) {
    let told = &*context.cast_const().cast::<Mutex<(usize, usize)>>();
    let is_put = wz_capi_pico::z_sample_kind(sample) == wz_capi_pico::Z_SAMPLE_KIND_PUT;
    let mut told = told.lock().unwrap();
    if is_put {
        told.0 += 1;
    } else {
        told.1 += 1;
    }
}

#[cfg(feature = "liveliness")]
impl Alive {
    /// `member` says it lives on `own`, and is told whether what lives on `other` does.
    fn of(member: &Member, own: &CStr, other: &CStr) -> Self {
        use wz_capi_pico::liveliness::{
            z_liveliness_declare_subscriber, z_liveliness_declare_token,
            z_liveliness_subscriber_options_t,
        };
        // SAFETY: as `Member::of`'s: what the closure is lent outlives the subscriber (`Drop`).
        unsafe {
            let view = |text: &CStr| {
                let mut view: z_view_keyexpr_t = std::mem::zeroed();
                assert_eq!(z_view_keyexpr_from_str(&mut view, text.as_ptr()), Z_OK);
                view
            };
            let session = z_session_loan(&member.session);
            let mut token = std::mem::zeroed();
            let named = view(own);
            let declared = z_liveliness_declare_token(
                session,
                &mut token,
                z_view_keyexpr_loan(&named),
                std::ptr::null(),
            );
            assert_eq!(declared, Z_OK);
            let told = Box::<Mutex<(usize, usize)>>::default();
            let mut closure = std::mem::zeroed();
            let context = std::ptr::from_ref(&*told).cast_mut().cast();
            assert_eq!(
                z_closure_sample(&mut closure, Some(on_token), None, context),
                Z_OK
            );
            let mut watch: z_owned_subscriber_t = std::mem::zeroed();
            let named = view(other);
            let mut options = z_liveliness_subscriber_options_t { history: true };
            let declared = z_liveliness_declare_subscriber(
                session,
                &mut watch,
                z_view_keyexpr_loan(&named),
                z_closure_sample_move(&mut closure),
                &mut options,
            );
            assert_eq!(declared, Z_OK);
            Self { token, watch, told }
        }
    }

    fn told(&self) -> (usize, usize) {
        *self.told.lock().unwrap()
    }
}

#[cfg(feature = "liveliness")]
impl Drop for Alive {
    fn drop(&mut self) {
        use wz_capi_pico::liveliness::{z_liveliness_token_move, z_liveliness_undeclare_token};
        // SAFETY: the token and the subscriber this owns, each let go of once.
        unsafe {
            z_undeclare_subscriber(z_subscriber_move(&mut self.watch));
            z_liveliness_undeclare_token(z_liveliness_token_move(&mut self.token));
        }
    }
}

/// A device that goes down and comes up again as it was takes no member from its group: each put
/// is refused while it is down, and once it is up both hear each other on the links they had, with
/// neither ever told that the other is gone. An IPv6 device loses its address as it goes down, so
/// no interface of the host holds it meanwhile. Turned red by a refused send that ends the group's
/// link (`wz_runtime_posix::datagram_loss::of_group_send`), and by an interface with no address
/// read as another (`wz_runtime_posix::interfaces::standing`).
#[cfg(feature = "liveliness")]
#[test]
#[ignore = "builds a network of its own (Layer M runs it)"]
fn a_device_down_for_a_while_takes_no_member_from_its_group() {
    let _program = crate::programs::admit();
    if enter_network(
        "multicast-loopback",
        &libtest_name!(a_device_down_for_a_while_takes_no_member_from_its_group),
        &[],
    ) == NetworkRun::RanInChild
    {
        return;
    }
    for (endpoint, address) in [
        (c"udp/239.255.77.86:7447#iface=wzmove0", "10.251.39.1/24"),
        (c"udp/[ff05::4d56]:7447#iface=wzmove0", "fd00:77:89::1/64"),
    ] {
        keeps_its_members(
            endpoint,
            address,
            || ip("link set wzmove0 down"),
            || {
                ip("link set wzmove0 up");
                if address.contains(':') {
                    hold("wzmove0", address);
                }
            },
        );
    }
}

/// Two members of the group `endpoint` names on `wzmove0`, which holds `address`, each saying it
/// lives, hear each other again once `comes` brought back what `goes` took, and neither was told
/// meanwhile that the other is gone.
#[cfg(feature = "liveliness")]
fn keeps_its_members(endpoint: &CStr, address: &str, goes: impl Fn(), comes: impl Fn()) {
    for &beside in READS_BESIDE {
        device("wzmove0", &[address]);
        let pair = [
            Member::reading(endpoint, beside),
            Member::reading(endpoint, beside),
        ];
        let names = [c"demo/alive/first", c"demo/alive/second"];
        let alive = [
            Alive::of(&pair[0], names[0], names[1]),
            Alive::of(&pair[1], names[1], names[0]),
        ];
        hear_each_other(&pair, c"before", "on the device as it was");
        stall::until("each member to be told of the other", || {
            alive.iter().all(|alive| alive.told().0 > 0)
        });
        goes();
        meet_the_absence(&pair);
        comes();
        hear_each_other(&pair, c"after", "once the device is back");
        for alive in &alive {
            assert_eq!(alive.told().1, 0, "{endpoint:?}: a member told gone");
        }
        drop((alive, pair));
        ip("link del wzmove0");
    }
}

/// Each value put as its device goes, is away for a while and is made again is heard by the other member,
/// refused to the program, or counted among the frames the other missed or refused: one the host took as
/// the device went or came, and told nobody of, too. The CONTROLs are values heard before the device goes and once it is back, and some
/// refused while it is away. Turned red by a count of what a member lost that is kept to the address it
/// lost it at (`MulticastDispatcher::frames_missed_by`).
#[cfg(feature = "session-counts")]
#[test]
#[ignore = "builds a network of its own (Layer M runs it)"]
fn each_value_put_as_a_device_goes_and_comes_back_is_heard_refused_or_counted() {
    use wz_capi_pico::session_counts::{zext_session_counts_t, zext_session_get_counts};

    /// Fewer puts than this may all be made before the member meets the device's absence.
    const MEETS_IT: usize = 100;

    let _program = crate::programs::admit();
    if enter_network(
        "multicast-loopback",
        &libtest_name!(each_value_put_as_a_device_goes_and_comes_back_is_heard_refused_or_counted),
        &[],
    ) == NetworkRun::RanInChild
    {
        return;
    }
    let counts = |member: &Member| {
        // SAFETY: a struct of this build's size, written by the call, of a session that stands.
        unsafe {
            let mut out: zext_session_counts_t = std::mem::zeroed();
            out.struct_size = std::mem::size_of::<zext_session_counts_t>();
            let read = zext_session_get_counts(z_session_loan(&member.session), &mut out);
            assert_eq!(read, Z_OK, "the counts of an open session");
            out.counts
        }
    };
    let unread = |member: &Member| {
        let counts = counts(member);
        counts.frames_missed + counts.frames_refused
    };
    let endpoint = c"udp/239.255.77.92:7447#iface=wzmove0";
    let address = "10.251.45.1/24";
    // One put at each look of the guard, which makes one a millisecond at most.
    for away in [50, 300, 1_300] {
        let case = format!("away for {away} puts");
        device("wzmove0", &[address]);
        let pair = [Member::of(endpoint), Member::of(endpoint)];
        let [putter, other] = &pair;
        stall::until("the members to hear each other", || {
            putter.puts(c"first");
            other.puts(c"first");
            pair.iter().all(|member| member.heard(c"first"))
        });
        // What one member puts is heard in its order, so each put before this one was heard or is counted.
        assert_eq!(putter.puts(c"settled"), Z_OK, "CONTROL: {case}");
        stall::until("the last of those to be heard", || other.heard(c"settled"));
        let unread_before = unread(other);
        let mut accepted: Vec<std::ffi::CString> = Vec::new();
        let (mut puts, mut refused) = (0_usize, 0_usize);
        let mut put_next = |accepted: &mut Vec<std::ffi::CString>| {
            let says = std::ffi::CString::new(format!("value-{puts}")).expect("no zero in it");
            puts += 1;
            if putter.puts(&says) == Z_OK {
                accepted.push(says);
            } else {
                refused += 1;
            }
            refused
        };
        stall::until("a value to be heard before the device goes", || {
            put_next(&mut accepted);
            other.heard(c"value-0")
        });
        ip("link del wzmove0");
        let mut made = 0;
        stall::until("the puts made while the device is away", || {
            let refused = put_next(&mut accepted);
            made += 1;
            made >= away && (away < MEETS_IT || refused > 0)
        });
        device("wzmove0", &[address]);
        let back_at = accepted.len();
        stall::until("a value put since the device is back to be heard", || {
            put_next(&mut accepted);
            accepted[back_at..].iter().any(|says| other.heard(says))
        });
        // Each value before the last was heard ahead of it, or is counted as it is.
        let refused = put_next(&mut accepted);
        stall::until("the last value to be heard", || {
            accepted.last().is_some_and(|last| other.heard(last))
        });
        let unheard = accepted.iter().filter(|says| !other.heard(says));
        let unheard = unheard.collect::<Vec<_>>();
        let counted = unread(other) - unread_before;
        assert!(
            u64::try_from(unheard.len()).is_ok_and(|unheard| unheard <= counted),
            "{unheard:?} accepted and unheard, {counted} counted, {refused} refused, {case}: {:?} {:?}",
            counts(putter),
            counts(other),
        );
        drop(pair);
        ip("link del wzmove0");
    }
}

/// A device deleted and made again under its name, with the address it had or another, takes no
/// member from its group either: the group's link is laid on it beneath the session, which knows
/// its peer and the peer's tokens all along. Turned red by a link that ends where another device
/// took its own's place (`GroupReceive::look_at_interface`), whose session tells its own watchers
/// the peer gone and then there again.
#[cfg(feature = "liveliness")]
#[test]
#[ignore = "builds a network of its own (Layer M runs it)"]
fn a_device_made_again_takes_no_member_from_its_group() {
    let _program = crate::programs::admit();
    if enter_network(
        "multicast-loopback",
        &libtest_name!(a_device_made_again_takes_no_member_from_its_group),
        &[],
    ) == NetworkRun::RanInChild
    {
        return;
    }
    for (endpoint, address, other) in [
        (
            c"udp/239.255.77.87:7447#iface=wzmove0",
            "10.251.40.1/24",
            "10.251.40.2/24",
        ),
        (
            c"udp/[ff05::4d57]:7447#iface=wzmove0",
            "fd00:77:8a::1/64",
            "fd00:77:8a::2/64",
        ),
    ] {
        for then in [address, other] {
            keeps_its_members(
                endpoint,
                address,
                || ip("link del wzmove0"),
                || device("wzmove0", &[then]),
            );
        }
    }
}

/// The far ends of the links `session` holds, as `z_link_dst` names them.
#[cfg(feature = "connectivity")]
fn far_ends(session: &z_owned_session_t) -> Vec<String> {
    link_ends(session).into_iter().map(|[_, far]| far).collect()
}

/// The near end and the far one of each link `session` holds, as `z_link_src` and `z_link_dst`
/// name them.
#[cfg(feature = "connectivity")]
fn link_ends(session: &z_owned_session_t) -> Vec<[String; 2]> {
    use wz_capi_pico::connectivity::{
        z_closure_link, z_closure_link_move, z_info_links, z_link_dst, z_link_src, z_loaned_link_t,
    };
    use wz_capi_pico::{
        z_owned_string_t, z_string_data, z_string_drop, z_string_len, z_string_loan, z_string_move,
    };
    unsafe extern "C" fn on_link(link: *mut z_loaned_link_t, context: *mut c_void) {
        let text = |read: unsafe extern "C" fn(
            *const z_loaned_link_t,
            *mut z_owned_string_t,
        ) -> ZResult| {
            let mut out: z_owned_string_t = std::mem::zeroed();
            assert_eq!(read(link, &mut out), Z_OK);
            let string = z_string_loan(&out);
            let (data, len) = (z_string_data(string), z_string_len(string));
            let bytes = std::slice::from_raw_parts(data.cast::<u8>(), len).to_vec();
            z_string_drop(z_string_move(&mut out));
            String::from_utf8(bytes).expect("a locator of UTF-8")
        };
        let ends = &*context.cast_const().cast::<Mutex<Vec<[String; 2]>>>();
        ends.lock()
            .unwrap()
            .push([text(z_link_src), text(z_link_dst)]);
    }
    let ends: Mutex<Vec<[String; 2]>> = Mutex::default();
    // SAFETY: a local closure whose context outlives the walk, which consumes it.
    unsafe {
        let mut each = std::mem::zeroed();
        let context = std::ptr::from_ref(&ends).cast_mut().cast();
        assert_eq!(
            z_closure_link(&mut each, Some(on_link), None, context),
            Z_OK
        );
        assert_eq!(
            z_info_links(
                z_session_loan(session),
                z_closure_link_move(&mut each),
                std::ptr::null_mut()
            ),
            Z_OK
        );
    }
    ends.into_inner().unwrap()
}

/// A group on a device that stays while its IPv6 address goes for another: each member is known to
/// the other by the address the device holds now. The kernel refuses no send from the one it lost,
/// so the members hear each other all along. Turned red by a member that does not ask for the
/// address again at its beacon (`wz_runtime_posix::interfaces::standing`).
#[cfg(feature = "connectivity")]
#[test]
#[ignore = "builds a network of its own (Layer M runs it)"]
fn a_member_sends_from_the_ipv6_address_its_device_holds_now() {
    let _program = crate::programs::admit();
    if enter_network(
        "multicast-loopback",
        &libtest_name!(a_member_sends_from_the_ipv6_address_its_device_holds_now),
        &[],
    ) == NetworkRun::RanInChild
    {
        return;
    }
    let endpoint = c"udp/[ff05::4d55]:7447#iface=wzmove0";
    device("wzmove0", &["fd00:77:87::1/64"]);
    let pair = [Member::of(endpoint), Member::of(endpoint)];
    let known_by = |address: &str| {
        stall::until(format_args!("each member to be known by {address}"), || {
            pair.iter()
                .all(|member| (far_ends(&member.session).iter()).any(|end| end.contains(address)))
        });
    };
    known_by("[fd00:77:87::1]");
    hold("wzmove0", "fd00:77:87::2/64");
    ip("addr del fd00:77:87::1/64 dev wzmove0");
    known_by("[fd00:77:87::2]");
    hear_each_other(&pair, c"after", "from the address the device holds now");
}

/// A group left to the host: the endpoint of the member that leaves it, that of the one that names
/// the device it is joined on, and the addresses of the devices there are.
#[cfg(all(
    feature = "config-policy",
    feature = "group-interface-auto",
    feature = "listen-in-background"
))]
struct Left {
    endpoint: &'static CStr,
    by_name: &'static CStr,
    /// The address of a device without a carrier, of one that is down, of one that carries no
    /// multicast, of the first that is fit, and of the one behind it.
    addresses: [&'static str; 5],
    /// One of the other family, which the group is not carried on.
    other_family: &'static str,
}

/// A member whose endpoint leaves the group's device to the host (`#iface=auto`) is in the group on
/// the first device that is up with a carrier, carries multicast, is no loopback and holds an
/// address of the group's family, as the host lists them: it hears and is heard by a member that names that
/// device, and its link names it too. The session opens under `listen-in-background`
/// whichever device there is, so an open that answers tells nothing of it. Turned red by a word read
/// as the name of a device the host has not, and by a device taken that is not fit or is behind.
#[cfg(all(
    feature = "config-policy",
    feature = "group-interface-auto",
    feature = "listen-in-background"
))]
#[test]
#[ignore = "builds a network of its own (Layer M runs it)"]
fn a_group_left_to_the_host_is_joined_on_its_first_fit_device() {
    let _program = crate::programs::admit();
    if enter_network(
        "multicast-loopback",
        &libtest_name!(a_group_left_to_the_host_is_joined_on_its_first_fit_device),
        &[],
    ) == NetworkRun::RanInChild
    {
        return;
    }
    // The network's own, ahead of the test's.
    ip("link del wzhost0");
    for left in [
        Left {
            endpoint: c"udp/239.255.77.87:7447#iface=auto",
            by_name: c"udp/239.255.77.87:7447#iface=wzauto4",
            addresses: [
                "10.251.40.6/32",
                "10.251.40.1/32",
                "10.251.40.2/32",
                "10.251.40.4/32",
                "10.251.40.5/32",
            ],
            other_family: "fd00:77:90::3/128",
        },
        Left {
            endpoint: c"udp/[ff05::4d57]:7447#iface=auto",
            by_name: c"udp/[ff05::4d57]:7447#iface=wzauto4",
            addresses: [
                "fd00:77:90::6/128",
                "fd00:77:90::1/128",
                "fd00:77:90::2/128",
                "fd00:77:90::4/128",
                "fd00:77:90::5/128",
            ],
            other_family: "10.251.40.3/32",
        },
    ] {
        let [unplugged, down, silent, fit, behind] = left.addresses;
        let names = [
            "wzauto0", "wzauto1", "wzauto2", "wzauto3", "wzauto4", "wzauto5",
        ];
        for (name, address) in
            names
                .iter()
                .zip([unplugged, down, silent, left.other_family, fit, behind])
        {
            device(name, &[address]);
        }
        ip("link set wzauto0 carrier off");
        stall::until("the device to be without a carrier", || {
            told("link", "wzauto0").contains("NO-CARRIER")
        });
        ip("link set wzauto1 down");
        ip("link set wzauto2 multicast off");
        let pair = [
            Member::stating(left.endpoint, &[(c"listen-in-background", c"on")]),
            Member::of(left.by_name),
        ];
        hear_each_other(&pair, c"auto", "on the first fit device");
        #[cfg(feature = "connectivity")]
        for [near, _] in link_ends(&pair[0].session) {
            assert!(near.ends_with("#iface=wzauto4"), "{near}");
        }
        drop(pair);
        for name in names {
            ip(&format!("link del {name}"));
        }
    }
}

/// A member whose endpoint leaves the group's device to the host waits for the first fit device
/// under `listen-in-background` where there is none, as one waits for the device its endpoint names,
/// and stays on it: gone and back it is that device the group is on again, though another came
/// meanwhile. A device called `auto` is the one the word names. The CONTROL is the open without the
/// policy, which answers where there is no fit device what it answers of a name no device has.
/// Turned red by a device chosen at the open alone, by one chosen anew at each join, and by the word
/// read ahead of a device's name.
#[cfg(all(
    feature = "config-policy",
    feature = "group-interface-auto",
    feature = "listen-in-background"
))]
#[test]
#[ignore = "builds a network of its own (Layer M runs it)"]
fn a_group_left_to_the_host_waits_for_a_fit_device_and_stays_on_it() {
    let _program = crate::programs::admit();
    if enter_network(
        "multicast-loopback",
        &libtest_name!(a_group_left_to_the_host_waits_for_a_fit_device_and_stays_on_it),
        &[],
    ) == NetworkRun::RanInChild
    {
        return;
    }
    // The network's own, which is fit.
    ip("link del wzhost0");
    let behind = &[(c"listen-in-background", c"on")];
    let left = c"udp/239.255.77.88:7447#iface=auto";
    let refused = open_answer(left);
    assert_ne!(refused, Z_OK, "no device is fit");
    assert_eq!(
        refused,
        open_answer(c"udp/239.255.77.88:7447#iface=wzauto1")
    );

    let waiting = Member::stating(left, behind);
    device("wzauto1", &["10.251.41.1/24"]);
    let pair = [waiting, Member::of(c"udp/239.255.77.88:7447#iface=wzauto1")];
    hear_each_other(&pair, c"came", "on the first device that came");
    ip("link del wzauto1");
    meet_the_absence(&pair);
    device("wzauto2", &["10.251.42.1/24"]);
    device("wzauto1", &["10.251.41.2/24"]);
    hear_each_other(&pair, c"back", "on the device they were on");
    drop(pair);

    device("auto", &["10.251.43.1/24"]);
    let member = Member::stating(left, behind);
    stall::until(
        "the member to be in the group on the device called so",
        || is_joined("auto", "239.255.77.88"),
    );
    assert!(!is_joined("wzauto2", "239.255.77.88"), "CONTROL");
    drop(member);
}

/// What the open of a peer in the group `endpoint` names answers where nothing goes on without it
/// (`listen-in-background` off).
#[cfg(all(
    feature = "config-policy",
    feature = "group-interface-auto",
    feature = "listen-in-background"
))]
fn open_answer(endpoint: &CStr) -> ZResult {
    // SAFETY: every value is made here and handed on by move, and the drop of a session no open
    // made is none.
    unsafe {
        let mut cfg = config_of(endpoint, &[(c"listen-in-background", c"off")]);
        let mut session: z_owned_session_t = std::mem::zeroed();
        let answer = z_open(&mut session, z_config_move(&mut cfg), std::ptr::null());
        z_session_drop(z_session_move(&mut session));
        answer
    }
}

/// Whether the device `name` is in the group of address `group`, as the host tells it.
#[cfg(all(
    feature = "config-policy",
    feature = "group-interface-auto",
    feature = "listen-in-background"
))]
fn is_joined(name: &str, group: &str) -> bool {
    told("maddr", name).contains(group)
}

/// What the host tells of the device `name` as `object`: its link, or the groups it is in.
#[cfg(all(
    feature = "config-policy",
    feature = "group-interface-auto",
    feature = "listen-in-background"
))]
fn told(object: &str, name: &str) -> String {
    let told = Command::new("ip")
        .args([object, "show", "dev", name])
        .output()
        .expect("run ip");
    String::from_utf8_lossy(&told.stdout).into_owned()
}

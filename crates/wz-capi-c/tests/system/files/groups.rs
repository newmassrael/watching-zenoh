// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The multicast groups a session reaches on the host: the one it scouts and answers on, and one it
//! listens on. A scouting group here is a test's own, on a port the kernel picked and the test
//! holds, joined on the loopback interface alone, so no node of the host or of another test is met;
//! a session names no interface of a group it listens on, so that one is of a network of its own. The
//! scouting tests are Linux's: a loopback that carries no group answers no look, and none of them ends.

#[cfg(any(feature = "multicast-transport", target_os = "linux"))]
use crate::session::a_put_crosses;
#[cfg(any(
    feature = "multicast-transport",
    all(feature = "peer-scouting", target_os = "linux")
))]
use crate::session::open;

/// A group of a test's own: on a port no other test is given while this holds it.
#[cfg(all(feature = "peer-scouting", target_os = "linux"))]
struct Group {
    /// The port on the address of the interface, which a member of the group binds none of.
    _held: std::net::UdpSocket,
    /// The group and its port, as `scouting/multicast/address` names one.
    at: std::net::SocketAddrV4,
}

#[cfg(all(feature = "peer-scouting", target_os = "linux"))]
impl Group {
    /// The address of the interface every group here is joined on.
    const ON: std::net::Ipv4Addr = std::net::Ipv4Addr::LOCALHOST;

    fn new() -> Self {
        let held = std::net::UdpSocket::bind((Self::ON, 0)).expect("a port on the loopback");
        let port = held.local_addr().expect("the held address").port();
        Self {
            _held: held,
            at: std::net::SocketAddrV4::new([239, 255, 77, 36].into(), port),
        }
    }

    /// The entries of a session that scouts this group, stating `more` besides.
    fn scouted<'a>(&self, mode: &str, more: &[(&'a str, &str)]) -> Vec<(&'a str, String)> {
        let mut entries = vec![
            ("mode", format!("{mode:?}")),
            ("scouting/multicast/enabled", "true".to_owned()),
            ("scouting/multicast/address", format!("\"{}\"", self.at)),
            ("scouting/multicast/interface", format!("\"{}\"", Self::ON)),
        ];
        entries.extend(more.iter().map(|(key, value)| (*key, str::to_owned(value))));
        entries
    }
}

/// So long that an open that waits it out is seen by nobody: one that returns did for its event.
#[cfg(all(feature = "peer-scouting", target_os = "linux"))]
const FOR_AN_EVENT: &str = "3600000";

/// A client with no endpoint to dial finds the peer that answers on its scouting group, opens to it
/// at the listener its Hello names, and hears what it puts: a listener the peer states, and the one
/// a peer that states none binds, as zenoh's does. Turned red by a peer that leaves its group
/// unanswered or names no listener, or a client that looks for nobody: the look then never ends.
#[cfg(all(feature = "peer-scouting", target_os = "linux"))]
#[test]
fn a_client_finds_a_peer_that_answers_its_scouting_group() {
    use wz_capi_c::result::Z_OK;

    let stated = ("listen/endpoints", "[\"tcp/127.0.0.1:0\"]");
    for listens in [&[stated][..], &[]] {
        let group = Group::new();
        let mut entries = vec![("scouting/delay", "0")];
        entries.extend_from_slice(listens);
        let (code, peer) = open(&group.scouted("peer", &entries));
        assert_eq!(code, Z_OK, "the peer opens");
        let (code, client) = open(&group.scouted("client", &[("scouting/timeout", FOR_AN_EVENT)]));
        assert_eq!(code, Z_OK, "the client opens to the peer that answered");
        a_put_crosses(&peer, &client, "wz/groups/found", 9);
    }
}

/// A peer that scouts connects to the peer that answers it, and its open, which states nothing to
/// dial, returns once that node is reached and not after `scouting/delay`. The answering peer scouts
/// for nobody, so the link is the finding one's dial. Turned red by a peer that connects to nothing
/// it finds, whose open is held the whole delay.
#[cfg(all(feature = "peer-scouting", target_os = "linux"))]
#[test]
fn a_peer_that_scouts_connects_to_the_peer_that_answers() {
    use wz_capi_c::result::Z_OK;

    let group = Group::new();
    let listens = ("listen/endpoints", "[\"tcp/127.0.0.1:0\"]");
    let nobody = ("scouting/multicast/autoconnect", "[]");
    // Whoever a peer connects to, its open waits out this delay for one that connects to it.
    let at_once = ("scouting/delay", "0");
    let (code, found) = open(&group.scouted("peer", &[listens, nobody, at_once]));
    assert_eq!(code, Z_OK, "the answering peer opens");
    let waits = ("scouting/delay", FOR_AN_EVENT);
    let (code, finding) = open(&group.scouted("peer", &[listens, waits]));
    assert_eq!(code, Z_OK, "the finding peer opens");
    a_put_crosses(&found, &finding, "wz/groups/scouted", 9);
}

/// `z_scout` hears the node that answers on the group its config names. Each window is a short one,
/// asked again until a Hello came: how long a host takes to answer is no part of it. Turned red by a
/// scout that asks on another group than its config's.
#[cfg(all(feature = "peer-scouting", target_os = "linux"))]
#[test]
fn z_scout_finds_the_node_answering_on_the_group_its_config_names() {
    use std::ffi::{c_void, CString};
    use std::sync::atomic::{AtomicUsize, Ordering};

    use wz_capi_c::abi::{
        z_loaned_hello_t, z_moved_closure_hello_t, z_moved_config_t, z_owned_closure_hello_t,
        z_owned_config_t,
    };
    use wz_capi_c::config::{z_config_default, z_config_loan_mut, zc_config_insert_json5};
    use wz_capi_c::result::Z_OK;
    use wz_capi_c::scout::{z_closure_hello, z_scout, z_scout_options_t, Z_WHATAMI_PEER};
    use wz_host_test_support::stall::until;

    unsafe extern "C" fn hear(_hello: *mut z_loaned_hello_t, context: *mut c_void) {
        // SAFETY: the context is the test's counter, which outlives each scout.
        unsafe { &*context.cast::<AtomicUsize>() }.fetch_add(1, Ordering::SeqCst);
    }

    let group = Group::new();
    let (code, _peer) = open(&group.scouted("peer", &[("scouting/delay", "0")]));
    assert_eq!(code, Z_OK, "the peer opens");
    let hellos = AtomicUsize::new(0);
    until("a Hello on the group", || {
        // SAFETY: the config and the closure are locals moved into the scout, which is over when it
        // returns; the options and the counter outlive it.
        unsafe {
            let mut config: z_owned_config_t = std::mem::zeroed();
            assert_eq!(z_config_default(&mut config), Z_OK);
            for (key, value) in [
                ("scouting/multicast/address", group.at.to_string()),
                ("scouting/multicast/interface", Group::ON.to_string()),
            ] {
                let name = CString::new(key).unwrap();
                let text = CString::new(format!("{value:?}")).unwrap();
                let into = z_config_loan_mut(&mut config);
                let taken = zc_config_insert_json5(into, name.as_ptr(), text.as_ptr());
                assert_eq!(taken, Z_OK, "{key} takes {value}");
            }
            let mut closure: z_owned_closure_hello_t = std::mem::zeroed();
            let context = (&hellos as *const AtomicUsize).cast_mut().cast();
            z_closure_hello(&mut closure, Some(hear), None, context);
            let options = z_scout_options_t {
                timeout_ms: 100,
                what: Z_WHATAMI_PEER,
            };
            let scouted = z_scout(
                (&mut config as *mut z_owned_config_t).cast::<z_moved_config_t>(),
                (&mut closure as *mut z_owned_closure_hello_t).cast::<z_moved_closure_hello_t>(),
                &options,
            );
            assert_eq!(scouted, Z_OK);
        }
        hellos.load(Ordering::SeqCst) > 0
    });
}

/// A member of `group` that is told the TTL of each datagram it reads.
#[cfg(all(feature = "peer-scouting", target_os = "linux"))]
fn member_told_ttls(group: &Group) -> std::net::UdpSocket {
    use socket2::{Domain, Socket, Type};
    use std::os::fd::AsRawFd;

    let member = Socket::new(Domain::IPV4, Type::DGRAM, None).expect("a UDP socket");
    // The session's own socket is bound to the group beside this one.
    member.set_reuse_address(true).expect("SO_REUSEADDR");
    member.set_reuse_port(true).expect("SO_REUSEPORT");
    member.bind(&group.at.into()).expect("a bind to the group");
    member
        .join_multicast_v4(group.at.ip(), &Group::ON)
        .expect("a join on the loopback");
    let on: libc::c_int = 1;
    // SAFETY: a live socket, and an option of the length stated.
    let told = unsafe {
        libc::setsockopt(
            member.as_raw_fd(),
            libc::IPPROTO_IP,
            libc::IP_RECVTTL,
            (&on as *const libc::c_int).cast(),
            std::mem::size_of::<libc::c_int>() as libc::socklen_t,
        )
    };
    assert_eq!(told, 0, "the kernel tells each datagram's TTL");
    member.into()
}

/// The next datagram `member` holds, by the IP TTL the kernel read off it, or none yet.
#[cfg(all(feature = "peer-scouting", target_os = "linux"))]
fn ttl_of_the_next(member: &std::net::UdpSocket) -> Option<libc::c_int> {
    use std::os::fd::AsRawFd;

    let (mut datagram, mut control) = ([0u8; 2048], [0u8; 256]);
    let mut place = libc::iovec {
        iov_base: datagram.as_mut_ptr().cast(),
        iov_len: datagram.len(),
    };
    // SAFETY: an all-zero `msghdr` is a valid empty one; the buffers it is given outlive the call,
    // whose answer bounds the walk of the control messages the kernel wrote.
    unsafe {
        let mut message: libc::msghdr = std::mem::zeroed();
        message.msg_iov = &mut place;
        message.msg_iovlen = 1;
        message.msg_control = control.as_mut_ptr().cast();
        message.msg_controllen = control.len() as _;
        if libc::recvmsg(member.as_raw_fd(), &mut message, libc::MSG_DONTWAIT) < 0 {
            let why = std::io::Error::last_os_error();
            assert_eq!(why.kind(), std::io::ErrorKind::WouldBlock, "recvmsg: {why}");
            return None;
        }
        let mut at = libc::CMSG_FIRSTHDR(&message);
        while !at.is_null() {
            if (*at).cmsg_level == libc::IPPROTO_IP && (*at).cmsg_type == libc::IP_TTL {
                return Some(std::ptr::read_unaligned(libc::CMSG_DATA(at).cast()));
            }
            at = libc::CMSG_NXTHDR(&message, at);
        }
    }
    panic!("the kernel told no TTL of a datagram");
}

/// A session's Scout leaves with the hop limit `scouting/multicast/ttl` names, and with one where
/// the config names none (the CONTROL, upstream's default), read off the IP header of the first
/// Scout that reaches a member of the group. Turned red by a key that does not reach the socket.
#[cfg(all(feature = "peer-scouting", target_os = "linux"))]
#[test]
fn a_scout_leaves_with_the_ttl_the_config_names_and_with_one_when_it_names_none() {
    use wz_capi_c::result::Z_OK;
    use wz_host_test_support::stall::until;

    for (stated, ttl) in [(None, 1), (Some("7"), 7), (Some("31"), 31)] {
        let group = Group::new();
        let member = member_told_ttls(&group);
        let stated: Vec<_> = stated
            .map(|ttl| ("scouting/multicast/ttl", ttl))
            .into_iter()
            .chain([("scouting/delay", "0")])
            .collect();
        let (code, _scouting) = open(&group.scouted("peer", &stated));
        assert_eq!(code, Z_OK, "the peer opens");
        let read = until("a Scout on the group", || ttl_of_the_next(&member));
        assert_eq!(read, ttl, "{stated:?}");
    }
}

/// The entries of a peer that listens on the loopback and scouts a group its host refuses in the
/// `isolated` network: an IPv6 one of a link's own scope, which a host binds in the zone of an
/// interface alone, where the one interface is the loopback, by which no group is scouted.
#[cfg(target_os = "linux")]
fn on_a_group_the_host_refuses() -> Vec<(&'static str, String)> {
    vec![
        ("scouting/multicast/enabled", "true".to_owned()),
        ("scouting/multicast/address", "\"[ff02::231]:0\"".to_owned()),
    ]
}

/// A peer whose scouting group the host will not bind is a session that could not be established, as
/// zenoh's open fails on its multicast bind; the same peer told not to scout opens (the CONTROL).
/// Turned red by a refusal read as a setting the open cannot honour (`Z_EINVAL`), which zenoh-c
/// never answers for an open that failed.
#[cfg(all(feature = "peer-scouting", target_os = "linux"))]
#[test]
fn a_peer_whose_scouting_group_the_host_refuses_could_not_be_established() {
    use wz_capi_c::result::Z_ENETWORK;
    use wz_codegen_build::{enter_network, libtest_name, NetworkRun};

    if enter_network(
        "isolated",
        &libtest_name!(a_peer_whose_scouting_group_the_host_refuses_could_not_be_established),
        &[],
    ) == NetworkRun::RanInChild
    {
        return;
    }
    let mut entries = on_a_group_the_host_refuses();
    entries.push(("mode", "\"peer\"".to_owned()));
    entries.push(("listen/endpoints", "[\"tcp/127.0.0.1:0\"]".to_owned()));
    let (code, _refused) = open(&entries);
    assert_eq!(code, Z_ENETWORK);
    entries.push(("scouting/multicast/enabled", "false".to_owned()));
    let (code, _peer) = open(&entries);
    assert_eq!(code, wz_capi_c::result::Z_OK, "CONTROL");
}

/// A peer of a build without `peer-scouting` uses its scouting group for nothing, whatever its
/// document says: it opens on a group the host would refuse its bind, where a peer that scouts fails
/// its open (the CONTROL, in the build that scouts), and a client that dials it reaches it. Turned
/// red by a peer that binds its group.
#[cfg(all(not(feature = "peer-scouting"), target_os = "linux"))]
#[test]
fn a_peer_without_its_scouting_binds_no_group() {
    use crate::session::{dialled, listening, port_of};
    use wz_codegen_build::{enter_network, libtest_name, NetworkRun};

    if enter_network(
        "isolated",
        &libtest_name!(a_peer_without_its_scouting_binds_no_group),
        &[],
    ) == NetworkRun::RanInChild
    {
        return;
    }
    let peer = listening("tcp/127.0.0.1:0", &on_a_group_the_host_refuses());
    let client = dialled(&format!("tcp/127.0.0.1:{}", port_of(&peer)), &[]);
    a_put_crosses(&client, &peer, "wz/groups/unscouted", 9);
}

/// Two peers that listen on one UDP multicast group join it, and a put of one reaches the other's
/// subscriber over it whole, the group plain and with its batches compressed
/// (`transport/multicast/compression/enabled`). The first listens on `tcp/` beside the group, as
/// zenoh's runtime holds a group beside its unicast links. Turned red by host links without the
/// host's joiner, which refuses the group and the open with it, by a build that holds a group only
/// alone, or by a member that writes or reads a compressing group's batch bare.
#[cfg(feature = "multicast-transport")]
#[test]
#[ignore = "multicast loopback e2e; Layer M runs via --layer M / WZ_RUN_LAYER_M=1 --ignored"]
fn two_peers_on_one_group_carry_a_put() {
    use wz_capi_c::result::Z_OK;
    use wz_codegen_build::{enter_network, libtest_name, NetworkRun};

    if enter_network(
        "multicast-loopback",
        &libtest_name!(two_peers_on_one_group_carry_a_put),
        &[],
    ) == NetworkRun::RanInChild
    {
        return;
    }
    let at = "udp/239.255.77.14:7533";
    let compressing = cfg!(feature = "transport_compression").then_some("true");
    for compressed in [Some("false"), compressing].into_iter().flatten() {
        let member = |listens: String| {
            let (code, session) = open(&[
                ("mode", "\"peer\"".to_owned()),
                ("listen/endpoints", listens),
                (
                    "transport/multicast/compression/enabled",
                    compressed.to_owned(),
                ),
            ]);
            assert_eq!(code, Z_OK, "a peer joins {at}, compressed {compressed}");
            session
        };
        let first = member(format!("[\"tcp/127.0.0.1:0\", {at:?}]"));
        let second = member(format!("[{at:?}]"));
        a_put_crosses(&second, &first, "wz/groups/put", 9);
    }
}

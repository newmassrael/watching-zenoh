// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The slot profile's stack over lwIP's datagram socket: the engine's own `IpStack`
//! (`LwipIpStack`) over [`LwipDatagram`], which is `wz_link_lwip::datagram`'s and re-exported
//! here with the heap form's links over it.
//!
//! ## One socket, read by every session a listener admitted
//!
//! On the slot profile, lwIP binds one socket to a port, so the sessions a listener admitted read the listener's
//! (`crate::listener`), each through its peer's lane of the engine's port
//! (`wz_runtime_coop::udp_lanes`): each is lent only the datagrams its own peer sent, and the
//! others' stay at the head of the queue for theirs. A link's socket is therefore `LwipSocket`,
//! a socket of its own or a lane. The lane's hold is the session's pump's (`LwipPump`) and not
//! its link's: it is given back when the session's task ends, so a peer whose session has ended
//! is read by the listener again (its datagrams dropped as strays, or a new `InitSyn` admitted)
//! and never holds the queue's head for a reader that is gone, while a handle to the session may
//! keep its slot, and the link in it, for longer.

#[cfg(feature = "session-slot")]
use core::net::{IpAddr, Ipv4Addr};
#[cfg(feature = "session-slot")]
use core::ops::Deref;

#[cfg(feature = "session-slot")]
use wz_link_lwip::LwipLink;
#[cfg(feature = "session-slot")]
use wz_runtime_coop::ip_stack::{IpDriverOf, IpStack};
#[cfg(feature = "session-slot")]
use wz_runtime_coop::session_drive::DriverPump;
#[cfg(feature = "session-slot")]
use wz_runtime_coop::stream_link::NoDial;
#[cfg(all(feature = "session-slot", feature = "session-unicast-accept"))]
use wz_runtime_coop::udp_lanes::{LaneHold, LaneSocket};
#[cfg(feature = "session-slot")]
use wz_session_core::byte_cells::{ByteCells, ByteSource};
#[cfg(all(feature = "session-slot", feature = "session-unicast-accept"))]
use wz_session_core::transport_refusal::LinkOpenError;

#[cfg(all(feature = "alloc", not(feature = "session-slot")))]
pub use wz_link_lwip::datagram::{
    lwip_ip_links, LwipIpLink, LwipIpLinks, LwipSockets, LWIP_LINK_TX_SLOTS,
};
pub use wz_link_lwip::datagram::{LwipDatagram, LwipDatagramError};

#[cfg(feature = "session-slot")]
use crate::links::{LwipLinks, StackHandle};

/// The socket of a session's `udp/` link on [`LwipIpStack`]: a socket of the link's own (a
/// dial's), or the listener's read through the lane of the peer it admitted.
#[cfg(all(feature = "session-slot", feature = "session-unicast-accept"))]
pub type LwipSocket<L = StackHandle> = LaneSocket<LwipDatagram<L>>;
/// The socket of a session's `udp/` link on [`LwipIpStack`]: a build that admits no session
/// dials each over a socket of its own.
#[cfg(all(feature = "session-slot", not(feature = "session-unicast-accept")))]
pub type LwipSocket<L = StackHandle> = LwipDatagram<L>;

/// What a session the listener admitted holds while it runs: its peer's lane of the listener's
/// socket, given back when the session's task ends.
#[cfg(all(feature = "session-slot", feature = "session-unicast-accept"))]
pub type AdmittedLane<L = StackHandle> = LaneHold<LwipDatagram<L>>;

/// The slot profile's stack over lwIP: the engine's own `IpStack`, whose `udp/` links are over
/// [`LwipSocket`]s bound in the [`LwipLinks`] it holds, whose `tcp/` links run over the streams
/// `D` opens (none by default; `crate::stream::LwipTcpDial` under `tcp`), and whose admitted
/// sessions hold their listener's lane.
#[cfg(all(feature = "session-slot", feature = "session-unicast-accept"))]
pub type LwipIpStack<L = StackHandle, D = NoDial> =
    IpStack<LwipSocket<L>, D, NoDial, AdmittedLane<L>>;
/// The slot profile's stack over lwIP: see the form with `session-unicast-accept`; a build that
/// admits no session holds nothing for one.
#[cfg(all(feature = "session-slot", not(feature = "session-unicast-accept")))]
pub type LwipIpStack<L = StackHandle, D = NoDial> = IpStack<LwipSocket<L>, D>;

/// The link of a session on [`LwipIpStack`]: the one link body every slot stack opens, holding its
/// socket in the place of the stack's sockets, the type an image names its session table, its
/// runtime and its sessions' handles by.
#[cfg(feature = "session-slot")]
pub type LwipBody<L = StackHandle, D = NoDial> = IpDriverOf<LwipSocket<L>, D>;

/// The pump of a session on [`LwipIpStack`], the type an image names its pump table and its task
/// cells by.
#[cfg(all(feature = "session-slot", feature = "session-unicast-accept"))]
pub type LwipPump<L = StackHandle, D = NoDial> = DriverPump<LwipBody<L, D>, AdmittedLane<L>>;
/// The pump of a session on [`LwipIpStack`]: see the form with `session-unicast-accept`.
#[cfg(all(feature = "session-slot", not(feature = "session-unicast-accept")))]
pub type LwipPump<L = StackHandle, D = NoDial> = DriverPump<LwipBody<L, D>>;

/// The receive table of every [`LwipIpStack`]: its links read each datagram where lwIP queued it
/// ([`DatagramSocket::LENT_CAPACITY`](wz_runtime_coop::udp_link::DatagramSocket::LENT_CAPACITY))
/// and claim no receive buffer.
#[cfg(feature = "session-slot")]
static NO_RX: ByteCells<0, 0> = ByteCells::new();

/// The stack of a node whose own address is `local`, binding its sockets in `links`, whose links
/// take the buffers their frames are encoded into from `frames`, a table the image declares with
/// a cell for each session it holds at once. A node of several addresses names the unspecified
/// one, and each link names its end by the address lwIP routes its peer from.
#[cfg(feature = "session-slot")]
pub fn lwip_ip_stack<L: Deref<Target = LwipLink> + Clone + 'static>(
    links: LwipLinks<L>,
    local: Ipv4Addr,
    frames: &'static dyn ByteSource,
) -> LwipIpStack<L> {
    IpStack::in_net(links, IpAddr::V4(local), &NO_RX, frames, NoDial).with_lane()
}

/// A socket bound for a listener (`crate::listener::SessionListener::listen`): on `port`, on every
/// address of the node, so each session it admits names its end by the address lwIP routes its
/// peer from. A full pool, like a port lwIP refuses, is [`LinkOpenError::Exhausted`].
#[cfg(all(feature = "session-slot", feature = "session-unicast-accept"))]
pub fn bind_listener<L: Deref<Target = LwipLink> + Clone + 'static>(
    links: &LwipLinks<L>,
    port: u16,
) -> Result<LwipDatagram<L>, LinkOpenError> {
    let socket = links.bind_socket(port)?;
    Ok(LwipDatagram::over(
        links.link().clone(),
        socket,
        Ipv4Addr::UNSPECIFIED,
    ))
}

#[cfg(all(test, feature = "session-slot", feature = "session-unicast-accept"))]
mod tests {
    use super::*;

    use core::net::SocketAddr;
    use std::boxed::Box;
    use std::vec::Vec;

    use wz_link_lwip::lwip_test_link;
    use wz_runtime_coop::udp_link::DatagramSocket;

    type Link = &'static LwipLink;

    /// The links a test binds its sockets in: on `static-link-storage` out of a leaked pool (a
    /// test is host code and may leak; an image declares the pool as a `static`).
    fn net(link: Link) -> LwipLinks<Link> {
        #[cfg(not(feature = "static-link-storage"))]
        {
            LwipLinks::new(link)
        }
        #[cfg(feature = "static-link-storage")]
        {
            LwipLinks::new(
                link,
                Box::leak(Box::new(wz_link_lwip::rx_sockets::SessionRxPool::<4>::new())),
            )
        }
    }

    fn at(port: u16) -> SocketAddr {
        SocketAddr::from(([127, 0, 0, 1], port))
    }

    /// Everything `socket` is lent now, each taken off its queue.
    fn drain<S: DatagramSocket<Error = LwipDatagramError>>(
        socket: &S,
    ) -> Vec<(Vec<u8>, SocketAddr)> {
        let mut got = Vec::new();
        while socket
            .lend_recv(wz_runtime_coop::udp_link::LendDatagram::new(
                &mut |bytes, from| {
                    got.push((bytes.to_vec(), from));
                    true
                },
            ))
            .expect("a sound socket")
        {}
        got
    }

    static LISTENER: crate::listener::SessionListener<2, Link> =
        crate::listener::SessionListener::new();

    /// The sessions a listener admitted read its one socket, each lent only its own peer's
    /// datagrams: one peer's at the head is not lent to the other's session, which finds nothing
    /// queued for it until that one is read. Each names its end by the address lwIP routes its peer
    /// from. Once a session's lane is given back, the listener reads its peer's datagrams again, as
    /// strays, so they do not hold the head for the others though the session's socket is still
    /// held. Turned red by a lend of the head to a session whose peer did not send it.
    #[test]
    fn each_session_of_a_listener_is_lent_its_own_peers_datagrams_only() {
        let (_gate, link) = lwip_test_link();
        let link: Link = Box::leak(Box::new(link));
        let net = net(link);
        assert!(LISTENER
            .listen(bind_listener(&net, 7495).expect("bind the listener"))
            .is_ok());
        let a = LwipDatagram::bind(&net, at(7496)).expect("peer a");
        let b = LwipDatagram::bind(&net, at(7497)).expect("peer b");
        // An InitSyn: the initialisation message, without its answer's flag.
        a.send_to(at(7495), &[0x01]).expect("sent");
        b.send_to(at(7495), &[0x01]).expect("sent");

        type Admitted = (LwipSocket<Link>, AdmittedLane<Link>);
        let mut admitted: Vec<Admitted> = Vec::new();
        let admit = |admitted: &mut Vec<Admitted>| {
            LISTENER.accept_pass(&mut |admission| {
                admitted.push(admission.into_link());
                Ok(())
            })
        };
        assert_eq!(admit(&mut admitted).admitted, 1, "a's InitSyn");
        assert_eq!(
            admit(&mut admitted).admitted,
            0,
            "a's InitSyn is a's session's to read"
        );
        assert_eq!(
            drain(&admitted[0].0),
            std::vec![(std::vec![0x01], at(7496))]
        );
        assert_eq!(admit(&mut admitted).admitted, 1, "b's InitSyn");
        assert_eq!(
            drain(&admitted[1].0),
            std::vec![(std::vec![0x01], at(7497))]
        );

        b.send_to(at(7495), b"to b").expect("sent");
        a.send_to(at(7495), b"to a").expect("sent");
        admitted[0].0.wait_readable(0);
        assert_eq!(
            admitted[0]
                .0
                .lend_recv(wz_runtime_coop::udp_link::LendDatagram::new(&mut |_, _| {
                    true
                })),
            Ok(false),
            "b's datagram at the head is not a's session's"
        );
        assert_eq!(
            drain(&admitted[1].0),
            std::vec![(b"to b".to_vec(), at(7497))]
        );
        assert_eq!(
            drain(&admitted[0].0),
            std::vec![(b"to a".to_vec(), at(7496))]
        );
        assert_eq!(admitted[0].0.local(), at(7495));

        assert_eq!(LISTENER.in_use(), 2);
        let (b_socket, b_lane) = admitted.pop().expect("b's session");
        drop(b_lane);
        assert_eq!(
            LISTENER.in_use(),
            1,
            "the lane went with the session's pump"
        );
        b.send_to(at(7495), b"late").expect("sent");
        a.send_to(at(7495), b"to a").expect("sent");
        assert_eq!(
            admit(&mut admitted).strays,
            1,
            "b's datagram is no session's once its lane is given back"
        );
        assert_eq!(
            drain(&admitted[0].0),
            std::vec![(b"to a".to_vec(), at(7496))]
        );
        drop(b_socket);
        assert_eq!(LISTENER.in_use(), 1, "a socket holds no lane");
    }
}

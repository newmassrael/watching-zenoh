// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The cooperative engine's TCP stream over lwIP (`tcp` feature) is `wz_link_lwip::stream`'s and
//! re-exported here; what stays is the slot profile's stack of a node whose links are all `tcp/`.

pub use wz_link_lwip::stream::{
    LwipTcpDial, LwipTcpListen, LwipTcpStream, Service, DIAL_TIMEOUT_MS,
};

/// The slot profile's stack of a node whose links are all `tcp/`: the engine's own `IpStack`,
/// which claims each link's buffers from the image's byte tables and yields the driver the session
/// host runs, over lwIP's stream and with no datagram socket (a `udp/` dial is
/// `LinkOpenError::Unsupported`, before any buffer is claimed). Its dial is [`LwipTcpDial`] and
/// its acceptor `stack.acceptor(LwipTcpListen::new(..))`.
#[cfg(feature = "session-slot")]
pub type LwipTcpStack<L, const RX: usize, const S: usize = 0> = wz_runtime_coop::ip_stack::IpStack<
    wz_runtime_coop::udp_link::NoDatagram,
    LwipTcpDial<L, RX, S>,
>;

#[cfg(all(test, feature = "session-slot"))]
mod tests {
    extern crate std;

    use core::net::{Ipv4Addr, SocketAddr};
    use std::vec::Vec;

    use wz_link_lwip::lwip_test_link;
    use wz_link_lwip::tcp::LwipTcpListener;
    #[cfg(feature = "static-link-storage")]
    use wz_link_lwip::tcp::TcpSocketPool;
    use wz_link_lwip::LwipLink;
    use wz_session_core::transport_refusal::LinkOpenError;

    use super::*;

    const RX: usize = 4096;

    /// A dial over `link`, on either profile: with `static-link-storage` its connections are made
    /// in a leaked pool of two cells, more than a test holds at once (a test is host code, free to
    /// leak; a firmware declares the pool as a `static`).
    fn dial(link: &LwipLink) -> LwipTcpDial<&LwipLink, RX, 2> {
        #[cfg(not(feature = "static-link-storage"))]
        {
            LwipTcpDial::new(link)
        }
        #[cfg(feature = "static-link-storage")]
        {
            LwipTcpDial::new(
                link,
                std::boxed::Box::leak(std::boxed::Box::new(TcpSocketPool::new())),
            )
        }
    }

    /// The stack is `Copy`, which the engine's admin node needs: it takes the stack as its host's
    /// and a copy of it as its binder (`AcceptingAdminNode::new(host, bind, acceptor, ..)`), so a
    /// node of `tcp/` links is that node over this stack with no node code of its own.
    #[test]
    fn the_tcp_slot_stack_is_copy_so_it_can_be_the_hosts_and_the_binders() {
        fn copy<T: Copy>() {}
        copy::<LwipTcpStack<&'static LwipLink, RX>>();
    }

    static SLOT_LISTENER: LwipTcpListener<RX, 2, 2> = LwipTcpListener::new();
    static SLOT_RX: wz_session_core::byte_cells::ByteCells<2_050, 2> =
        wz_session_core::byte_cells::ByteCells::new();
    static SLOT_TX: wz_session_core::byte_cells::ByteCells<2_050, 2> =
        wz_session_core::byte_cells::ByteCells::new();

    /// The engine's slot stack over lwIP's streams: a `tcp/` dial and an accept yield the drivers a
    /// session host runs, the buffers of both from the image's tables, a `udp/` dial is refused as
    /// unsupported before a buffer is claimed, and a batch crosses each way through the drivers.
    /// On both storage profiles: `static-link-storage` with `session-slot` is a node's real one.
    #[test]
    fn a_tcp_only_slot_stack_dials_and_accepts_tcp_and_refuses_udp_as_unsupported() {
        use wz_runtime_coop::link_body::LinkBody;
        use wz_runtime_coop::session_drive::{Accept, Bind, Locator, SessionDatagramLink};
        use wz_session_core::link::{BoxedLinkDriver, LinkSendOutcome};
        use wz_session_core::reliability::Reliability;

        let (_gate, link) = lwip_test_link();
        let link: &'static LwipLink = std::boxed::Box::leak(std::boxed::Box::new(link));
        wz_link_lwip::test_bind::tcp_listen(&SLOT_LISTENER, 47_601).unwrap();

        let mut stack = LwipTcpStack::<&'static LwipLink, RX, 2>::new(
            core::net::IpAddr::V4(Ipv4Addr::LOCALHOST),
            &SLOT_RX,
            &SLOT_TX,
            dial(link),
        );
        let router = SocketAddr::from(([127, 0, 0, 1], 47_601));
        assert!(
            matches!(
                stack.bind(Locator::udp(router)),
                Err(LinkOpenError::Unsupported)
            ),
            "no datagram socket: permanent, and nothing claimed"
        );
        assert_eq!(SLOT_RX.in_use() + SLOT_TX.in_use(), 0);

        let mut acceptor = stack.acceptor(LwipTcpListen::new(link, &SLOT_LISTENER));
        let client = stack.bind(Locator::tcp(router)).expect("a tcp/ link");
        assert!(
            matches!(&client, LinkBody::Flow(flow) if !flow.is_datagram())
                && client.batch_length_prefixed()
        );
        let mut server = None;
        for _ in 0..4_000 {
            if let Some(driver) = acceptor.accept().expect("the listener is sound") {
                server = Some(driver);
                break;
            }
        }
        let server = server.expect("the connection that arrived");
        assert_eq!(SLOT_RX.in_use(), 2, "both links took a receive buffer");

        fn carry(
            from: &impl BoxedLinkDriver,
            to: &impl SessionDatagramLink,
            batch: &[u8],
        ) -> Option<Vec<u8>> {
            assert!(matches!(
                from.send_blocking(batch, Reliability::Reliable),
                LinkSendOutcome::Sent
            ));
            let mut got = None;
            for _ in 0..4_000 {
                to.service();
                to.recv_with(&mut |bytes| got = Some(bytes.to_vec()));
                if got.is_some() {
                    break;
                }
            }
            got
        }
        assert_eq!(
            carry(&client, &server, &[3u8; 400]).as_deref(),
            Some(&[3u8; 400][..]),
            "client to server"
        );
        assert_eq!(
            carry(&server, &client, &[4u8; 700]).as_deref(),
            Some(&[4u8; 700][..]),
            "server to client"
        );
    }
}

// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The Windows host's WebSocket links: Winsock's TCP connections, the performance counter and the
//! system's generator as what `wz_runtime_coop::ws_link` opens its `ws/` links with
//! (`WindowsWsOpen`), as the POSIX half's `PosixWsOpen` is at its own. The handshake and the
//! framing are that module's; a client's key and the seed of its mask keys are drawn from
//! `ProcessPrng` ([`WindowsEntropy`](super::WindowsEntropy)) at each dial.

wz_runtime_coop::with_heap_link_seams! {
    use wz_runtime_coop::ws_link::{WsLinks, WsOpen, WsSource};
    use wz_runtime_coop::ClockSource;
    use wz_session_core::entropy::{EntropySource, EntropyUnavailable};

    use super::stream::WindowsTcpDial;

    /// Winsock's TCP connections, the performance counter and the system's generator as a
    /// stack's WebSocket links open them.
    #[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
    pub struct WindowsWsOpen {
        /// The dial each `ws/` connection and port is opened with.
        dial: WindowsTcpDial,
    }

    impl WindowsWsOpen {
        /// An opener whose connections and ports keep the build's `tcp-keepalive`.
        pub const DEFAULT: Self = Self {
            dial: WindowsTcpDial::DEFAULT,
        };

        /// This opener with its connections and ports kept alive as `keepalive` says: the value
        /// of `tcp-keepalive` in the snapshot of the session that opens them.
        pub const fn keeping_alive(
            mut self,
            keepalive: wz_session_core::policy::TcpKeepalive,
        ) -> Self {
            self.dial = self.dial.keeping_alive(keepalive);
            self
        }
    }

    impl WsOpen for WindowsWsOpen {
        type Dial = WindowsTcpDial;

        fn stream_dial(&self) -> &WindowsTcpDial {
            &WindowsTcpDial::DEFAULT
        }
    }

    impl WsSource for WindowsWsOpen {
        fn now_us(&self) -> u64 {
            super::WindowsClock.now_us()
        }

        fn fill_entropy(&self, out: &mut [u8]) -> Result<(), EntropyUnavailable> {
            super::WindowsEntropy.try_fill_bytes(out)
        }
    }

    /// The links of a stack `S` with WebSocket links over Winsock's TCP connections beside them:
    /// what a cooperative engine on this host dials and listens on `ws/` locators with
    /// (`WindowsWsLinks::<S>::new(links, WindowsWsOpen::DEFAULT, handshakes)`).
    pub type WindowsWsLinks<S, N = wz_runtime_coop::link_cells::OneTask> =
        WsLinks<S, WindowsWsOpen, N>;
}

wz_runtime_coop::with_heap_link_seams! {
    #[cfg(test)]
    mod tests {
        use super::*;
        use core::net::{IpAddr, Ipv4Addr, SocketAddr};

        use wz_runtime_coop::session_drive::{
            LinkListener, Locator, PendingDial, SessionDatagramLink, SessionLinks,
        };
        use wz_session_core::link::{BoxedLinkDriver, LinkEndsText, LinkSendOutcome};
        use wz_session_core::reliability::Reliability;

        use super::super::links::WindowsLinks;

        const LOOPBACK: IpAddr = IpAddr::V4(Ipv4Addr::LOCALHOST);

        /// The opener hands each `ws/` dial and listen the TCP dial it was given, so a session's
        /// `tcp-keepalive` reaches the connections and ports its WebSocket links run over, at each
        /// of its values. Turned red by an opener that hands the build's dial whatever it holds.
        #[test]
        fn an_opener_dials_and_listens_kept_alive_as_it_was_given() {
            use wz_session_core::policy::TcpKeepalive;
            for keepalive in [TcpKeepalive::On, TcpKeepalive::OsDefault] {
                let open = WindowsWsOpen::DEFAULT.keeping_alive(keepalive);
                assert_eq!(
                    open.stream_dial(),
                    &WindowsTcpDial::DEFAULT.keeping_alive(keepalive),
                    "{keepalive:?}"
                );
            }
        }

        /// A dial and a listener of the host's links on its loopback upgrade one connection between
        /// them, each link names itself a WebSocket, and a batch the client sends arrives whole at
        /// the server. Turned red by an opener that dials no connection, draws no entropy, or keeps
        /// no time, or by a listener the dial cannot reach.
        #[test]
        fn a_dial_and_a_listener_upgrade_a_loopback_connection() {
            let links =
                WindowsWsLinks::new(WindowsLinks::new(LOOPBACK, WindowsTcpDial::DEFAULT), WindowsWsOpen::DEFAULT, 1);
            let listener = links
                .open_listener(Locator::ws(SocketAddr::new(LOOPBACK, 0)))
                .expect("a listener");
            let port = listener
                .local()
                .as_ws()
                .expect("a ws/ listener")
                .at
                .port();
            assert_ne!(port, 0, "the port the host chose");
            let mut dial = links
                .begin_initiator(Locator::ws(SocketAddr::new(LOOPBACK, port)))
                .expect("a dial begun");
            let (mut client, mut server) = (None, None);
            for _ in 0..2_000 {
                if client.is_none() {
                    client = dial.poll().map(|made| made.expect("upgraded"));
                }
                if server.is_none() {
                    server = listener.accept().expect("no failure");
                }
                if client.is_some() && server.is_some() {
                    break;
                }
                std::thread::sleep(std::time::Duration::from_millis(1));
            }
            let (client, server) = (client.expect("the client"), server.expect("the server"));
            let ends = client.sink().link_endpoints().expect("both ends");
            assert_eq!(ends.dst.as_str(), std::format!("ws/127.0.0.1:{port}"));
            let ends = server.sink().link_endpoints().expect("both ends");
            assert_eq!(ends.src.as_str(), std::format!("ws/127.0.0.1:{port}"));

            assert_eq!(
                client.sink().send_blocking(b"zenoh", Reliability::Reliable),
                LinkSendOutcome::Sent,
                "the client's link takes the batch"
            );
            let mut got = None;
            for _ in 0..2_000 {
                server
                    .pump()
                    .recv_with(&mut |bytes| got = Some(std::vec::Vec::from(bytes)));
                if got.is_some() {
                    break;
                }
                std::thread::sleep(std::time::Duration::from_millis(1));
            }
            assert_eq!(got.as_deref(), Some(&b"zenoh"[..]));
        }
    }
}

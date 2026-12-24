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
    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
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
            &self.dial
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
    }
}

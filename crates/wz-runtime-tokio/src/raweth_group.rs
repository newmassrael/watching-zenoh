// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
//
//! Open-debt item 911 — a multicast group over raw Ethernet: the link zenoh-pico's raweth
//! transport runs a multicast session over (`vendor/zenoh-pico/src/transport/raweth/`), as a
//! [`MulticastLinkDriver`] the group face drives
//! like a UDP group.
//!
//! What pico does on it, and so what this link does:
//!
//! - every frame carries ONE zenoh datagram behind pico's 16- or 20-byte header
//!   ([`wz_session_core::raweth_link`]), and each goes to the destination the endpoint's
//!   `mapping` gives the key of the message it carries, the first entry when it carries none
//!   or a key no entry meets (`vendor/zenoh-pico/src/transport/raweth/tx.c` @
//!   `_Z_CLEAN_RETURN_IF_ERR(_zp_raweth_set_socket(keyexpr, &ztm->_common._link->_socket._raweth),`);
//! - a frame from a source the `whitelist` does not name is dropped, and a member is the source
//!   MAC its frames come from (`vendor/zenoh-pico/src/link/transport/udp/raweth_unix.c` @
//!   `(void)memcpy((uint8_t *)addr->start, (header_addr + ETH_ALEN), sizeof(ETH_ALEN));`);
//! - nothing filters on the ethertype: the socket takes every frame of the interface
//!   (`ETH_P_ALL`), and what does not deframe is not zenoh;
//! - a datagram holds the frame less its header, `min(1514, batch)` in all
//!   (`_ZP_MAX_ETH_FRAME_SIZE`), while the JOIN advertises the group's batch.
//!
//! The group's members are keyed by address, as on UDP; a source MAC is given the IPv6
//! link-local address its modified EUI-64 makes (RFC 4291 appendix A), which is unique per MAC
//! and names it in a member listing.
//!
//! The socket is behind [`RawEthCarrier`]: `AF_PACKET`
//! needs `CAP_NET_RAW`, which an unprivileged run does not have, and the link above it is the
//! same over any carrier of whole frames
//! ([`AfPacketCarrier`] is the one a session opens).

use std::io;
use std::sync::{Arc, Mutex};

use tokio::io::unix::AsyncFd;
use wz_packet_socket::raweth_socket::AfPacketSocket;
use wz_session_core::link::{LinkEvent, LostCause, RxFrame, TxFrame};
use wz_session_core::raweth_link::{frame, mac_text, RethLocator, RethRoutes, MAX_ETH_FRAME_SIZE};
// A member's key is the session core's, which both engines' raweth groups name it by.
pub use wz_session_core::raweth_link::{member_address, member_locator};
use wz_session_core::reliability::Reliability;

use crate::multicast_glue::{MulticastDatagramSender, MulticastLinkDriver};
use crate::LinkDriver;

/// A carrier of whole raweth frames: one send is one frame on the medium, one receive one frame
/// off it.
pub trait RawEthCarrier: Send + Sync + 'static {
    /// Write one frame.
    fn send_frame(&self, frame: &[u8])
        -> impl core::future::Future<Output = io::Result<()>> + Send;
    /// Read one frame into `buf`, returning its length.
    fn recv_frame(
        &self,
        buf: &mut [u8],
    ) -> impl core::future::Future<Output = io::Result<usize>> + Send;
}

/// The carrier a session opens: an `AF_PACKET` socket bound to the endpoint's interface, read
/// and written through the reactor.
pub struct AfPacketCarrier {
    socket: AsyncFd<AfPacketSocket>,
}

impl AfPacketCarrier {
    /// Open the socket on `interface`. Fails without `CAP_NET_RAW`, as pico's `_z_open_raweth`
    /// does.
    pub fn open(interface: &str) -> io::Result<Self> {
        let socket = AfPacketSocket::open(interface)?;
        socket.set_nonblocking()?;
        // SAFETY: `AfPacketSocket` owns its descriptor and closes it only when dropped, which the
        // `AsyncFd` does last, and its `as_raw_fd` returns that one descriptor on every call.
        let socket =
            unsafe { AsyncFd::register(socket) }.map_err(|refused| refused.into_parts().1)?;
        Ok(Self { socket })
    }
}

impl RawEthCarrier for AfPacketCarrier {
    async fn send_frame(&self, frame: &[u8]) -> io::Result<()> {
        use wz_packet_socket::raweth_socket::RawEthIo;
        loop {
            let mut ready = self.socket.writable().await?;
            match ready.try_io(|socket| socket.get_ref().send_frame(frame)) {
                Ok(result) => return result.map(drop),
                Err(_would_block) => continue,
            }
        }
    }

    async fn recv_frame(&self, buf: &mut [u8]) -> io::Result<usize> {
        use wz_packet_socket::raweth_socket::RawEthIo;
        loop {
            let mut ready = self.socket.readable().await?;
            match ready.try_io(|socket| socket.get_ref().recv_frame(buf)) {
                Ok(result) => return result,
                Err(_would_block) => continue,
            }
        }
    }
}

/// A group over raw Ethernet, as the endpoint `endpoint` configures it, on `carrier`.
pub struct RawEthGroupDriver<C> {
    carrier: Option<Arc<C>>,
    endpoint: Arc<RethLocator>,
    routes: Arc<Mutex<RethRoutes>>,
}

impl<C: RawEthCarrier> RawEthGroupDriver<C> {
    /// The link `endpoint` describes, over `carrier`.
    pub fn new(carrier: C, endpoint: RethLocator) -> Self {
        Self {
            carrier: Some(Arc::new(carrier)),
            endpoint: Arc::new(endpoint),
            routes: Arc::new(Mutex::new(RethRoutes::default())),
        }
    }
}

impl RawEthGroupDriver<AfPacketCarrier> {
    /// Open the link `endpoint` describes on its interface's socket.
    pub fn open_endpoint(endpoint: RethLocator) -> io::Result<Self> {
        let carrier = AfPacketCarrier::open(endpoint.interface())?;
        Ok(Self::new(carrier, endpoint))
    }
}

impl<C: RawEthCarrier> LinkDriver for RawEthGroupDriver<C> {
    async fn open(&mut self) -> io::Result<()> {
        match self.carrier {
            Some(_) => Ok(()),
            None => Err(io::Error::new(
                io::ErrorKind::NotConnected,
                "the raweth link was closed",
            )),
        }
    }

    async fn send(&mut self, frame: &TxFrame<'_>, _reliability: Reliability) -> io::Result<()> {
        self.datagram_sender()?.send(frame.bytes).await
    }

    async fn close(&mut self) -> io::Result<()> {
        self.carrier = None;
        Ok(())
    }

    async fn poll_event(&mut self) -> LinkEvent {
        let Some(carrier) = self.carrier.as_ref() else {
            return LinkEvent::Lost {
                cause: LostCause::PeerClosed,
            };
        };
        let mut buf = vec![0u8; MAX_ETH_FRAME_SIZE];
        loop {
            let n = match carrier.recv_frame(&mut buf).await {
                Ok(n) => n,
                Err(_) => {
                    return LinkEvent::Lost {
                        cause: LostCause::OsError(0),
                    }
                }
            };
            if let Some((payload, src)) = self.endpoint.admit(&buf[..n]) {
                return LinkEvent::Rx(RxFrame::with_src(payload.to_vec(), src));
            }
        }
    }
}

impl<C: RawEthCarrier> MulticastLinkDriver for RawEthGroupDriver<C> {
    type Sender = RawEthGroupSender<C>;

    fn datagram_sender(&self) -> io::Result<RawEthGroupSender<C>> {
        let carrier = self.carrier.clone().ok_or_else(|| {
            io::Error::new(io::ErrorKind::NotConnected, "the raweth link was closed")
        })?;
        Ok(RawEthGroupSender {
            carrier,
            endpoint: self.endpoint.clone(),
            routes: self.routes.clone(),
        })
    }

    /// The link's own MAC, and the destination of a message no mapping entry names.
    fn group_locators(&self) -> io::Result<(String, String)> {
        Ok((
            format!("reth/{}", mac_text(&self.endpoint.smac)),
            format!("reth/{}", mac_text(&self.endpoint.mapping_for(None).dmac)),
        ))
    }

    /// The frame less the widest header a mapping entry makes.
    fn frame_budget(&self) -> u16 {
        self.endpoint.frame_budget()
    }
}

/// The send half of a [`RawEthGroupDriver`]: frames each datagram for the destination its
/// message's key maps to.
pub struct RawEthGroupSender<C> {
    carrier: Arc<C>,
    endpoint: Arc<RethLocator>,
    routes: Arc<Mutex<RethRoutes>>,
}

impl<C: RawEthCarrier> RawEthGroupSender<C> {
    /// The index of the mapping entry `datagram` goes by
    /// ([`RethRoutes`](wz_session_core::raweth_link::RethRoutes)).
    fn route(&self, datagram: &[u8]) -> usize {
        self.routes
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .route(&self.endpoint, datagram)
    }
}

impl<C: RawEthCarrier> MulticastDatagramSender for RawEthGroupSender<C> {
    fn send(&self, datagram: &[u8]) -> impl core::future::Future<Output = io::Result<()>> + Send {
        let header = self.endpoint.header_for(self.route(datagram));
        let framed = frame(&header, datagram)
            .map_err(|e| io::Error::new(io::ErrorKind::InvalidInput, e.to_string()));
        let carrier = self.carrier.clone();
        async move { carrier.send_frame(&framed?).await }
    }
}

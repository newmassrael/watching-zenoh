// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The sockets the links of a composer's stacks hold, each by what it is, its type and the flow it
//! is held for, and the ones of them a place gives no rank. A link that holds a socket of no rank
//! in its place is refused at its open as one the build cannot open
//! (`LinkOpenError::Unsupported`), so a composer's test states that its place ranks every socket
//! the stacks it composes hold, each read off the stack that holds it rather than off the place.

use core::any::TypeId;

pub use wz_runtime_coop::erased_socket::{Flow, PlacedSockets};
use wz_runtime_coop::ip_stack::{HeldDatagram, IpLinks};
use wz_runtime_coop::stream_link::StreamDial;
use wz_runtime_coop::udp_link::DatagramSocket;

/// One socket a stack's links hold.
#[derive(Debug, Clone, Copy)]
pub struct Held {
    name: &'static str,
    id: TypeId,
    flow: Flow,
}

impl Held {
    /// A socket of type `S` held for `flow`, named `name` where a place gives it no rank.
    pub fn of<S: 'static>(name: &'static str, flow: Flow) -> Self {
        Self {
            name,
            id: TypeId::of::<S>(),
            flow,
        }
    }

    /// What the socket is.
    pub fn name(&self) -> &'static str {
        self.name
    }

    /// Whether the place `P` gives the socket a rank, and so holds it.
    pub fn ranked_in<P: PlacedSockets>(&self) -> bool {
        P::rank_of(self.id, self.flow).is_some()
    }
}

/// The names of the sockets of `held` the place `P` gives no rank.
pub fn unranked<P: PlacedSockets>(held: &[Held]) -> impl Iterator<Item = &'static str> + '_ {
    held.iter()
        .filter(|socket| !socket.ranked_in::<P>())
        .map(Held::name)
}

/// The sockets the links of a stack hold, read off the stack's type.
pub trait HeldSockets {
    /// Each socket the links hold.
    fn held() -> impl AsRef<[Held]>;
}

/// The IP stack's links hold their datagram socket (the socket itself, or the link socket a build
/// that listens on `udp/` holds it as) and the streams their `tcp/` and `tls/` dials open.
impl<U, D, L, G, N, X, P, E> HeldSockets for IpLinks<U, D, L, G, N, X, P, E>
where
    U: DatagramSocket + 'static,
    D: StreamDial,
    D::Stream: 'static,
    L: StreamDial,
    L::Stream: 'static,
    N: HeldDatagram<U>,
    <N as HeldDatagram<U>>::Socket: 'static,
{
    fn held() -> impl AsRef<[Held]> {
        [
            Held::of::<<N as HeldDatagram<U>>::Socket>(
                "the stack's datagram socket",
                Flow::Datagram,
            ),
            Held::of::<D::Stream>("the stream of the stack's tcp/ dial", Flow::Stream),
            Held::of::<L::Stream>("the stream of the stack's tls/ dial", Flow::Stream),
        ]
    }
}

/// The sockets a link over the program's transport holds: its stream, its datagram socket and
/// the socket a group it joined sends by.
#[cfg(feature = "app-transport")]
pub fn app() -> [Held; 3] {
    use wz_runtime_coop::app_link::{AppDatagramSocket, AppGroupSocket, AppStreamSocket};
    [
        Held::of::<AppStreamSocket>("the program's stream", Flow::Stream),
        Held::of::<AppDatagramSocket>("the program's datagram socket", Flow::Datagram),
        Held::of::<AppGroupSocket>("the program's group socket", Flow::Datagram),
    ]
}

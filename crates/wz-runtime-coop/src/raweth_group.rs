// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! A multicast group over raw Ethernet on this engine: the link zenoh-pico's raweth transport
//! runs a multicast session over (`vendor/zenoh-pico/src/transport/raweth/`), as a
//! [`GroupTransport`] joined as a UDP group's is, whose datagrams leave by a socket of its own
//! ([`RawEthSocket`]) under the one datagram link every group sends by.
//!
//! What the link does with each frame is the session core's (`wz_session_core::raweth_link`), and
//! the tokio engine's raweth group does the same with it: a datagram goes behind pico's header to
//! the destination the endpoint's `mapping` gives its message's key ([`RethRoutes`]), a frame is
//! read from a source the `whitelist` names as the member its MAC keys
//! ([`RethLocator::admit`]), and the group frames its batches to what one frame carries
//! ([`RethLocator::frame_budget`]). What this module adds is the device, the host's raw socket on
//! the endpoint's interface ([`RawEthOpen`], [`RawEthDevice`]), and the joiner that opens it for
//! a `reth/` group and hands every other group to the joiner it wraps ([`RawethJoiner`]).
//!
//! [`GroupTransport`]: crate::group_transport::GroupTransport
//! [`RawEthOpen`]: crate::raweth_group::RawEthOpen
//! [`RawEthDevice`]: crate::raweth_group::RawEthDevice
//! [`RawEthSocket`]: crate::raweth_group::RawEthSocket
//! [`RawethJoiner`]: crate::raweth_group::RawethJoiner
//! [`RethLocator::admit`]: wz_session_core::raweth_link::RethLocator::admit
//! [`RethLocator::frame_budget`]: wz_session_core::raweth_link::RethLocator::frame_budget
//! [`RethRoutes`]: wz_session_core::raweth_link::RethRoutes

use alloc::boxed::Box;
use core::ffi::c_int;
use core::marker::PhantomData;
use core::net::{Ipv4Addr, SocketAddr, SocketAddrV4};

use wz_session_core::byte_cells::ByteBuf;
use wz_session_core::group_locator::GroupLocator;
use wz_session_core::raweth_link::{
    frame_into, RethLocator, RethRoutes, MAX_ETH_FRAME_SIZE, TAGGED_FRAME_BUDGET,
};

use crate::atomic::Arc;
use crate::datagram_loss::DatagramLoss;
use crate::erased_socket::Present;
use crate::group_transport::{
    EitherGroup, GroupBuffer, GroupHalves, GroupJoiner, GroupOptions, GroupReceive, GroupRx,
    GroupSend, GroupSocket, GroupTransport, JoinedGroup, OverGroup, RxBytes, SplitGroup,
};
use crate::session_drive::{NoWaits, WaitOn};
use crate::sync::{LockKind, Shared};
use crate::udp_link::{DatagramLink, DatagramSocket, Received};
use wz_session_core::transport_refusal::LinkOpenError;

/// One end of a raw Ethernet medium: whole frames written to and read from one interface, by a
/// group's two halves at once.
pub trait RawEthDevice {
    /// Write one frame: [`GroupSend::Full`] when the device has no room for it now, which nothing
    /// was written to, and [`GroupSend::Failed`] when the host refused it otherwise.
    fn send_frame(&self, frame: &[u8]) -> GroupSend;

    /// Read the next frame into `buf`, cut to it, and say how long what was read is; `None` when
    /// no frame is queued.
    fn recv_frame(&self, buf: &mut [u8]) -> Option<usize>;

    /// Wait up to `timeout_us` microseconds for the device to take another frame, and answer
    /// whether it will and how many microseconds the wait took
    /// (`DatagramSocket::wait_to_send`).
    fn wait_to_send(&self, timeout_us: u64) -> (bool, u64);

    /// Hold the caller up to `timeout_us` microseconds (`DatagramSocket::hold_for`). The
    /// provided answer is a device that cannot.
    #[cfg(feature = "fragment-pacing")]
    fn hold_for(&self, timeout_us: u64) -> (bool, u64) {
        let _ = timeout_us;
        (false, 0)
    }

    /// What a host waits on for the device's next frame ([`GroupTransport::input_wait`]); `None`,
    /// the provided answer, for a device that gives none.
    fn input_wait(&self) -> Option<WaitOn> {
        None
    }

    /// What a host waits on for the device to take another frame ([`GroupTransport::room_wait`]):
    /// by default the handle [`Self::input_wait`] names, since a handle names the device and the
    /// wait made on it ([`crate::session_drive::LinkWaits::wait_room`]) asks for room; `None` for
    /// a device that gives none.
    fn room_wait(&self) -> Option<WaitOn> {
        self.input_wait()
    }
}

/// What opens the device of the interface a `reth/` group names.
pub trait RawEthOpen {
    /// The device it opens.
    type Device: RawEthDevice + Send + Sync + 'static;

    /// The device bound to `interface`: [`LinkOpenError::Refused`] when the host does not open it
    /// (no such interface, no privilege for a raw socket), as pico's `_z_open_raweth` fails.
    fn open(&self, interface: &str) -> Result<Self::Device, LinkOpenError>;
}

/// How long one wait of a blocking send for the device's room lasts before it is made again.
const ROOM_WAIT_US: u64 = 1_000_000;

/// The sending end of a raw Ethernet group on a device `D`: a datagram goes behind pico's header
/// to the destination the endpoint's `mapping` gives its message's key. Its one peer is the group,
/// so the address a datagram is sent to names nothing here, and it receives nothing: the
/// group's other half reads the device ([`RawEthReceive`]).
pub struct RawEthSocket<D> {
    device: Arc<D>,
    endpoint: RethLocator,
    out: <Shared as LockKind>::Mutex<FrameOut>,
    /// Whether a send a full device refuses waits for its room, as pico's send blocks on its
    /// socket; one that does not answers that there was none.
    waits: bool,
}

/// What each frame is made with: the routes the fragment chains under way go by, and the buffer
/// the frame is written into.
struct FrameOut {
    routes: RethRoutes,
    frame: Box<[u8]>,
}

impl<D: RawEthDevice> RawEthSocket<D> {
    fn new(device: Arc<D>, endpoint: RethLocator) -> Option<Self> {
        let frame = crate::link_storage::zeroed_bytes(MAX_ETH_FRAME_SIZE)?.into_boxed_slice();
        Some(Self {
            device,
            endpoint,
            out: Shared::wrap(FrameOut {
                routes: RethRoutes::default(),
                frame,
            }),
            waits: false,
        })
    }

    /// Offer `datagram`, framed, to the device. One a full device did not take is offered again,
    /// and is routed then as if this offer had not been: the last fragment of a chain ends the
    /// chain's route.
    fn offer(&self, datagram: &[u8]) -> GroupSend {
        Shared::with(&self.out, |out| {
            let before = out.routes;
            let header = self
                .endpoint
                .header_for(out.routes.route(&self.endpoint, datagram));
            let Ok(len) = frame_into(&header, datagram, &mut out.frame) else {
                return GroupSend::Failed;
            };
            let sent = self
                .device
                .send_frame(out.frame.get(..len).unwrap_or_default());
            if sent == GroupSend::Full {
                out.routes = before;
            }
            sent
        })
    }
}

impl<D: RawEthDevice + Send + Sync + 'static> DatagramSocket for RawEthSocket<D> {
    /// What the device did with a datagram it did not take.
    type Error = GroupSend;
    type Carried = Present;
    type Waits = NoWaits;
    type Net = ();
    /// What a frame carries behind the widest header a mapping makes, whatever this one's.
    const LINK: DatagramLink = DatagramLink {
        mtu: TAGGED_FRAME_BUDGET as usize,
        ..DatagramLink::UDP
    };

    // A group's socket is made by its join.
    fn bind(_net: &(), _at: SocketAddr) -> Result<Self, GroupSend> {
        Err(GroupSend::Failed)
    }

    fn local(&self) -> SocketAddr {
        GROUP
    }

    fn lost_datagram(error: &GroupSend) -> Option<DatagramLoss> {
        // A frame the host refused is lost alone: pico's link goes on, and its next send may leave.
        match error {
            GroupSend::Full => Some(DatagramLoss::NoRoom),
            GroupSend::Lost => None,
            GroupSend::Sent | GroupSend::Failed => Some(DatagramLoss::Refused),
        }
    }

    fn send_to(&self, _to: SocketAddr, bytes: &[u8]) -> Result<(), GroupSend> {
        let mut sent = self.offer(bytes);
        if sent == GroupSend::Full && self.waits {
            // The device has one writer, so the room a wait found is this datagram's.
            while !self.device.wait_to_send(ROOM_WAIT_US).0 {}
            sent = self.offer(bytes);
        }
        match sent {
            GroupSend::Sent => Ok(()),
            refused => Err(refused),
        }
    }

    fn wait_to_send(&self, timeout_us: u64) -> (bool, u64) {
        self.device.wait_to_send(timeout_us)
    }

    fn send_wait(&self) -> Option<WaitOn> {
        self.device.room_wait()
    }

    #[cfg(feature = "fragment-pacing")]
    fn hold_for(&self, timeout_us: u64) -> (bool, u64) {
        self.device.hold_for(timeout_us)
    }

    fn wait_readable(&self, _timeout_ms: c_int) {}

    fn times_out(&self) -> bool {
        false
    }

    fn recv_waiting_by(
        &self,
        _right: crate::read_right::ReadRight<'_>,
        _buf: &mut [u8],
    ) -> Result<Option<Received>, GroupSend> {
        Ok(None)
    }

    fn try_recv_by(
        &self,
        _right: crate::read_right::ReadRight<'_>,
        _buf: &mut [u8],
    ) -> Result<Option<Received>, GroupSend> {
        Ok(None)
    }

    fn lost_cause_of(_: &GroupSend) -> Option<wz_session_core::link::LostCause> {
        None
    }

    fn local_toward(&self, _: core::net::SocketAddr) -> core::net::SocketAddr {
        DatagramSocket::local(self)
    }

    fn interfaces_of(&self, _: core::net::IpAddr, _: &mut dyn FnMut(&str)) -> bool {
        false
    }
}

/// The address the group goes by where a link names its peer by one: raw Ethernet has none.
const GROUP: SocketAddr = SocketAddr::V4(SocketAddrV4::new(Ipv4Addr::UNSPECIFIED, 0));

/// A group over raw Ethernet, as its endpoint configures it, on a device `D`. The device is
/// shared by the half that sends and the half that receives, so a send made while a datagram the
/// receive lent is read (a reply its reader answers) reaches it. `L` is the buffer its session
/// lends, which its receive half holds ([`GroupRx`]).
pub struct RawEthGroup<D, L: RxBytes = ByteBuf> {
    /// `None` once the group is left: it sends nothing after.
    socket: Option<RawEthSocket<D>>,
    /// The largest datagram one frame carries.
    budget: u16,
    /// The buffer its receive half holds.
    rx: PhantomData<fn() -> L>,
}

/// The half of a [`RawEthGroup`] that receives: the device it shares with the half that sends,
/// and the buffer each frame is read into, a frame longer than it cut, and a cut frame does not
/// deframe, so a lent buffer shorter than a frame drops the frames it cannot hold.
pub struct RawEthReceive<D, L: RxBytes = ByteBuf> {
    /// `None` once the group is left: it reads nothing after.
    device: Option<Arc<D>>,
    endpoint: RethLocator,
    rx: GroupRx<Box<[u8]>, L>,
}

impl<D: RawEthDevice + Send + Sync + 'static, L: RxBytes> RawEthGroup<D, L> {
    /// The group `endpoint` describes, on `device`, its two halves made apart, reading into what
    /// the session gave it: a buffer it lent, or one of the group's own of the length it sized or
    /// of the largest frame. `None` when the heap has no room for a buffer of the group's own.
    pub fn new(device: D, endpoint: RethLocator, rx: GroupBuffer<L>) -> Option<GroupHalves<Self>> {
        let rx = GroupRx::given(rx, MAX_ETH_FRAME_SIZE, |len| {
            crate::link_storage::zeroed_bytes(len).map(alloc::vec::Vec::into_boxed_slice)
        })?;
        let device = Arc::new(device);
        Some(GroupHalves {
            receive: RawEthReceive {
                device: Some(Arc::clone(&device)),
                endpoint: endpoint.clone(),
                rx,
            },
            transport: Self {
                budget: endpoint.frame_budget(),
                socket: Some(RawEthSocket::new(device, endpoint)?),
                rx: PhantomData,
            },
        })
    }
}

impl<U, D: RawEthDevice + Send + Sync + 'static, L: RxBytes> GroupSocket<U> for RawEthGroup<D, L> {
    fn open_link<O: OverGroup<U>>(self, holds: bool, over: O) -> Result<(), LinkOpenError> {
        let socket = self.socket.ok_or(LinkOpenError::Unsupported)?;
        over.other(
            RawEthSocket {
                waits: !holds,
                ..socket
            },
            GROUP,
        )
    }
}

impl<D: RawEthDevice, L: RxBytes> RawEthReceive<D, L> {
    /// Lend the next frame of a source the whitelist names, as its member's datagram, to `f`. A
    /// frame of another protocol on the interface, or from a source the whitelist does not name, is
    /// read past.
    fn receive(&mut self, f: &mut dyn FnMut(&[u8], SocketAddr)) -> bool {
        let Some(device) = self.device.as_ref() else {
            return false;
        };
        loop {
            let Some(len) = device.recv_frame(self.rx.as_mut_slice()) else {
                return false;
            };
            let frame = self.rx.as_slice().get(..len).unwrap_or_default();
            if let Some((datagram, from)) = self.endpoint.admit(frame) {
                f(datagram, from);
                return true;
            }
        }
    }
}

// The half split out is boxed, so the device lives as long as it may.
impl<D: RawEthDevice + Send + Sync + 'static, L: RxBytes> GroupTransport for RawEthGroup<D, L> {
    fn open(&mut self) -> bool {
        self.socket.is_some()
    }

    fn close(&mut self) {
        self.socket = None;
    }

    fn service(&self) {}

    /// pico's raweth link has no carrier to report.
    fn carrier_up(&self) -> bool {
        true
    }

    fn send_to_group(&mut self, datagram: &[u8]) {
        let _ = self.try_send_to_group(datagram);
    }

    fn try_send_to_group(&mut self, datagram: &[u8]) -> GroupSend {
        self.socket
            .as_ref()
            .map_or(GroupSend::Failed, |socket| socket.offer(datagram))
    }

    fn room_wait(&self) -> Option<WaitOn> {
        self.socket.as_ref().and_then(DatagramSocket::send_wait)
    }

    // The half that receives is made apart ([`RawEthReceive`]): the half that sends reads nothing.
    fn recv_with(&mut self, _f: &mut dyn FnMut(&[u8], SocketAddr)) -> bool {
        false
    }

    fn frame_budget(&self) -> u16 {
        self.budget
    }
}

impl<D: RawEthDevice + Send + Sync + 'static, L: RxBytes> SplitGroup for RawEthGroup<D, L> {
    type Receive = RawEthReceive<D, L>;
}

impl<D: RawEthDevice, L: RxBytes> GroupReceive for RawEthReceive<D, L> {
    fn recv_with(&mut self, f: &mut dyn FnMut(&[u8], SocketAddr)) -> bool {
        self.receive(f)
    }

    fn input_wait(&self) -> Option<WaitOn> {
        self.device.as_ref().and_then(|device| device.input_wait())
    }

    fn close(&mut self) {
        self.device = None;
    }
}

/// The joiner of a stack whose host also opens raw Ethernet: a `reth/` group is joined on the
/// device `O` opens on its interface, and every other group by the joiner `J` it wraps.
pub struct RawethJoiner<J, O> {
    inner: J,
    raweth: O,
}

impl<J, O> RawethJoiner<J, O> {
    /// `inner`'s groups, and the `reth/` groups of the devices `raweth` opens.
    pub fn new(inner: J, raweth: O) -> Self {
        Self { inner, raweth }
    }
}

// The two kinds of group are one closed type, each the joiner's own: a session holds either by
// value and calls it with no table between.
impl<L: RxBytes, J: GroupJoiner<L>, O: RawEthOpen> GroupJoiner<L> for RawethJoiner<J, O> {
    type Transport = EitherGroup<J::Transport, RawEthGroup<O::Device, L>>;

    fn join(
        &self,
        group: &GroupLocator,
        options: GroupOptions,
        rx: GroupBuffer<L>,
        joined: &JoinedGroup<'_>,
    ) -> Result<GroupHalves<Self::Transport>, LinkOpenError> {
        let Some(endpoint) = group.raweth() else {
            return self
                .inner
                .join(group, options, rx, joined)
                .map(GroupHalves::left);
        };
        // A raw Ethernet group has no socket loopback to set, so a group that states one is not
        // joined without it.
        if options.loopback.is_some() {
            return Err(LinkOpenError::Unsupported);
        }
        let device = self.raweth.open(endpoint.interface())?;
        RawEthGroup::new(device, endpoint.clone(), rx)
            .map(GroupHalves::right)
            .ok_or(LinkOpenError::Exhausted)
    }

    fn choose_interface(&self, group: &mut wz_session_core::group_locator::UdpGroup) -> bool {
        self.inner.choose_interface(group)
    }

    // A raw Ethernet group has no port another shares; the UDP groups are the wrapped joiner's.
    fn groups_apart(&self) -> crate::group_transport::GroupsApart {
        self.inner.groups_apart()
    }
}

#[cfg(test)]
mod tests {
    extern crate std;

    use super::*;
    use crate::group_transport::NoGroups;
    use alloc::collections::VecDeque;
    use alloc::string::String;
    use alloc::vec::Vec;
    use core::cell::RefCell;
    use std::sync::Mutex;
    use wz_session_core::group_locator::{parse_group_locator, PairRule};
    use wz_session_core::raweth_link::{
        deframe, frame, member_address, RawEthHeader, DEFAULT_ETHTYPE,
    };

    /// What a group of a session that lent no buffer is handed.
    const UNSIZED: GroupBuffer = GroupBuffer::Unsized;

    const OWN: [u8; 6] = [0x02, 0, 0, 0, 0, 0x01];
    #[cfg(feature = "reassembly")]
    const ENTRY_A: [u8; 6] = [0x02, 0, 0, 0, 0, 0xaa];
    const ENTRY_B: [u8; 6] = [0x02, 0, 0, 0, 0, 0xbb];
    // The mappings name their keys literally: this crate's tests build the session core without
    // its default features, so its matcher has no wildcards and a pattern's entry would meet no
    // key, which would route every datagram by the first entry whatever its key.
    #[cfg(feature = "reassembly")]
    const MAPPED: &str = "reth/02:00:00:00:00:01#mapping=demo/a#02:00:00:00:00:aa#,\
                          demo/b/x#02:00:00:00:00:bb#0005";

    /// A device that names its input's handle and nothing more.
    struct NamedDevice;

    impl RawEthDevice for NamedDevice {
        fn send_frame(&self, _frame: &[u8]) -> GroupSend {
            GroupSend::Sent
        }

        fn recv_frame(&self, _buf: &mut [u8]) -> Option<usize> {
            None
        }

        fn wait_to_send(&self, _timeout_us: u64) -> (bool, u64) {
            (true, 0)
        }

        fn input_wait(&self) -> Option<WaitOn> {
            Some(WaitOn::Socket(5))
        }
    }

    /// A device that names only its input's handle names its room by the same handle. Turned red
    /// by a provided `RawEthDevice::room_wait` that names nothing.
    #[test]
    fn a_device_that_names_its_input_names_its_room_by_the_same_handle() {
        assert_eq!(NamedDevice.room_wait(), Some(WaitOn::Socket(5)));
    }

    /// The link a `reth/` group sends through frames its batches to what an Ethernet frame carries
    /// behind the widest header, which no group's own budget is under. The CONTROL is a `udp/`
    /// link, held to UDP's. Turned red by a socket that answers for UDP's link
    /// (`DatagramSocket::LINK`), whose messages past 1,450 bytes leave in fragments.
    #[test]
    fn a_groups_link_frames_to_what_an_ethernet_frame_carries() {
        use crate::erased_socket::OneDatagram;
        use crate::stream_link::StreamFlow;
        use wz_session_core::link::UDP_LINK_MTU;

        let reth = parse_group_locator("reth/02:00:00:00:00:01#iface=e0", PairRule::OF_THE_BUILD)
            .expect("reth");
        let endpoint = reth.raweth().expect("a raw Ethernet group").clone();
        let budget = usize::from(endpoint.frame_budget());
        let socket = RawEthSocket::new(Arc::new(NamedDevice), endpoint).expect("the heap has room");
        let link = StreamFlow::<OneDatagram<RawEthSocket<NamedDevice>>>::initiator(socket, GROUP)
            .expect("the place holds the socket's type");
        assert_eq!(link.link_mtu(), 1514 - 20);
        assert!(link.link_mtu() <= budget);
        assert_eq!(DatagramLink::UDP.mtu, UDP_LINK_MTU, "CONTROL");
    }

    /// The medium the devices share: the frames written to it, the frames queued to be read,
    /// whether it is full and takes no more, and how often its room was waited for.
    #[derive(Default)]
    struct Medium {
        sent: Vec<Vec<u8>>,
        queued: VecDeque<Vec<u8>>,
        full: bool,
        waits: usize,
    }

    struct Wire(Arc<Mutex<Medium>>);

    impl RawEthDevice for Wire {
        fn send_frame(&self, frame: &[u8]) -> GroupSend {
            let mut medium = self.0.lock().expect("the medium");
            if medium.full {
                return GroupSend::Full;
            }
            medium.sent.push(frame.to_vec());
            GroupSend::Sent
        }

        fn recv_frame(&self, buf: &mut [u8]) -> Option<usize> {
            let frame = self.0.lock().expect("the medium").queued.pop_front()?;
            let len = frame.len().min(buf.len());
            buf.get_mut(..len)?.copy_from_slice(frame.get(..len)?);
            Some(len)
        }

        // The medium drains as it is waited for, in the whole of the wait.
        fn wait_to_send(&self, timeout_us: u64) -> (bool, u64) {
            let mut medium = self.0.lock().expect("the medium");
            medium.waits += 1;
            medium.full = false;
            (true, timeout_us)
        }
    }

    /// Opens a [`Wire`] on the medium, and records the interface it was asked for; refuses the
    /// interface `down`.
    struct Opener {
        medium: Arc<Mutex<Medium>>,
        opened: RefCell<Vec<String>>,
    }

    impl RawEthOpen for Opener {
        type Device = Wire;

        fn open(&self, interface: &str) -> Result<Wire, LinkOpenError> {
            if interface == "down" {
                return Err(LinkOpenError::Refused);
            }
            self.opened.borrow_mut().push(String::from(interface));
            Ok(Wire(Arc::clone(&self.medium)))
        }
    }

    fn joiner(medium: &Arc<Mutex<Medium>>) -> RawethJoiner<NoGroups, Opener> {
        RawethJoiner::new(
            NoGroups,
            Opener {
                medium: Arc::clone(medium),
                opened: RefCell::default(),
            },
        )
    }

    /// The halves of the reth group `endpoint` names, joined on `medium`.
    fn joined(medium: &Arc<Mutex<Medium>>, endpoint: &str) -> GroupHalves<impl SplitGroup> {
        let group =
            parse_group_locator(endpoint, PairRule::OF_THE_BUILD).expect("a group endpoint");
        let mut joined = joiner(medium)
            .join(
                &group,
                GroupOptions::default(),
                UNSIZED,
                &JoinedGroup::read(None, &core::cell::Cell::new(None), []),
            )
            .expect("a reth group joins");
        assert!(joined.transport.open());
        joined
    }

    /// A put on `key` behind the transport header `head` (a frame or a fragment) and the SN `0`.
    fn put(head: u8, key: &[u8]) -> Vec<u8> {
        let mut bytes = alloc::vec![head, 0x00, 0x3d, 0x00, key.len() as u8];
        bytes.extend_from_slice(key);
        bytes.extend_from_slice(&[0x01, 0x01, b'x']);
        bytes
    }

    /// The destination of each frame written to the medium.
    #[cfg(feature = "reassembly")]
    fn destinations(medium: &Arc<Mutex<Medium>>) -> Vec<[u8; 6]> {
        medium
            .lock()
            .expect("the medium")
            .sent
            .iter()
            .map(|sent| deframe(sent).expect("a raweth frame").0.dmac)
            .collect()
    }

    /// A `reth/` group is joined on the device of the interface it names, which refuses it when
    /// the host does, and any other group is the wrapped joiner's. Turned red by a joiner that
    /// hands a `reth/` group to the wrapped one.
    #[test]
    fn a_reth_group_opens_its_interface_and_another_is_the_wrapped_joiners() {
        let medium = Arc::default();
        let joiner = joiner(&medium);
        let reth = parse_group_locator("reth/02:00:00:00:00:01#iface=eth9", PairRule::OF_THE_BUILD)
            .expect("reth");
        let group = joiner
            .join(
                &reth,
                GroupOptions::default(),
                UNSIZED,
                &JoinedGroup::read(None, &core::cell::Cell::new(None), []),
            )
            .expect("a reth group joins")
            .transport;
        assert_eq!(joiner.raweth.opened.borrow().as_slice(), ["eth9"]);
        assert_eq!(group.frame_budget(), 1514 - 16);
        let udp = parse_group_locator("udp/224.0.0.224:7446", PairRule::OF_THE_BUILD).expect("udp");
        assert!(matches!(
            joiner.join(
                &udp,
                GroupOptions::default(),
                UNSIZED,
                &JoinedGroup::read(None, &core::cell::Cell::new(None), [])
            ),
            Err(LinkOpenError::Unsupported)
        ));
        let down = parse_group_locator("reth/02:00:00:00:00:01#iface=down", PairRule::OF_THE_BUILD)
            .expect("reth");
        assert!(matches!(
            joiner.join(
                &down,
                GroupOptions::default(),
                UNSIZED,
                &JoinedGroup::read(None, &core::cell::Cell::new(None), [])
            ),
            Err(LinkOpenError::Refused)
        ));
    }

    /// The wrapped joiner names the interface a `udp/` group's endpoint leaves open. The CONTROL is a
    /// wrapped joiner that names none. Turned red by a composition that asks nobody.
    #[test]
    fn a_udp_groups_interface_is_named_by_the_wrapped_joiner() {
        struct Names;
        impl<L: RxBytes> GroupJoiner<L> for Names {
            type Transport = crate::group_transport::NoGroup;

            fn join(
                &self,
                _group: &GroupLocator,
                _options: GroupOptions,
                _rx: GroupBuffer<L>,
                _joined: &JoinedGroup<'_>,
            ) -> Result<GroupHalves<Self::Transport>, LinkOpenError> {
                Err(LinkOpenError::Unsupported)
            }

            fn choose_interface(
                &self,
                group: &mut wz_session_core::group_locator::UdpGroup,
            ) -> bool {
                group.name_iface("eth9")
            }
        }
        let read = |by: &dyn Fn(&mut wz_session_core::group_locator::UdpGroup) -> bool| {
            let mut group =
                parse_group_locator("udp/224.0.0.224:7446#iface=auto", PairRule::OF_THE_BUILD)
                    .expect("udp");
            let udp = group.udp_mut().expect("a UDP group");
            let named = by(udp);
            (named, udp.iface().map(String::from))
        };
        let medium = Arc::default();
        let none = joiner(&medium);
        let names = RawethJoiner::new(Names, none.raweth);
        assert_eq!(
            read(&|group| GroupJoiner::<ByteBuf>::choose_interface(&names, group)),
            (true, Some(String::from("eth9")))
        );
        assert_eq!(
            read(&|group| GroupJoiner::<ByteBuf>::choose_interface(&joiner(&medium), group)),
            (false, Some(String::from("auto"))),
            "CONTROL"
        );
    }

    /// A `reth/` group that states a loopback is not joined, and no device is opened for it: a
    /// raw Ethernet group has no socket loopback to set. Red when the joiner opens the device
    /// and drops the statement.
    #[test]
    fn a_reth_group_that_states_a_loopback_is_not_joined() {
        let medium = Arc::default();
        let joiner = joiner(&medium);
        let reth = parse_group_locator("reth/02:00:00:00:00:01#iface=eth9", PairRule::OF_THE_BUILD)
            .expect("reth");
        let stated = GroupOptions {
            loopback: Some(wz_session_core::policy::MulticastLoopback::On),
        };
        assert!(matches!(
            joiner.join(
                &reth,
                stated,
                UNSIZED,
                &JoinedGroup::read(None, &core::cell::Cell::new(None), [])
            ),
            Err(LinkOpenError::Unsupported)
        ));
        assert!(joiner.raweth.opened.borrow().is_empty());
    }

    /// A datagram leaves from the link's own MAC for the entry its message's key meets, tagged as
    /// the entry is; a frame is read from a source the whitelist names as the member its MAC
    /// keys, and a frame from another source or of another protocol is read past. A group left
    /// sends nothing and does not open again.
    #[test]
    fn a_datagram_leaves_for_its_entry_and_a_named_source_is_read() {
        let medium = Arc::default();
        let GroupHalves {
            transport: mut group,
            receive: mut half,
        } = joined(
            &medium,
            "reth/02:00:00:00:00:01#mapping=demo/a#02:00:00:00:00:aa#,\
             demo/b/x#02:00:00:00:00:bb#0005;whitelist=02:00:00:00:00:03",
        );
        assert_eq!(group.frame_budget(), 1514 - 20);
        let datagram = put(0x25, b"demo/b/x");
        assert_eq!(group.try_send_to_group(&datagram), GroupSend::Sent);
        let sent = medium
            .lock()
            .expect("the medium")
            .sent
            .first()
            .cloned()
            .expect("a frame");
        let (header, payload) = deframe(&sent).expect("a raweth frame");
        assert_eq!(
            (header.dmac, header.smac, header.vlan),
            (ENTRY_B, OWN, Some(5))
        );
        assert_eq!(payload, &datagram[..]);

        let from = |smac| {
            frame(&RawEthHeader::new(OWN, smac, DEFAULT_ETHTYPE, 0), b"hello").expect("a frame")
        };
        medium.lock().expect("the medium").queued.extend([
            from([0x02, 0, 0, 0, 0, 0x04]),
            alloc::vec![0u8; 8],
            from([0x02, 0, 0, 0, 0, 0x03]),
        ]);
        let mut read = Vec::new();
        assert!(half.recv_with(&mut |bytes, src| read.push((bytes.to_vec(), src))));
        assert_eq!(
            read,
            [(b"hello".to_vec(), member_address([0x02, 0, 0, 0, 0, 0x03]))]
        );
        assert!(!half.recv_with(&mut |_, _| panic!("nothing more is queued")));

        group.close();
        assert_eq!(group.try_send_to_group(&datagram), GroupSend::Failed);
        assert!(!group.open(), "a group left does not open again");
    }

    /// The two halves of a group share its device: a datagram sent while the receive half lends a
    /// frame (a reply its reader answers) leaves on the medium, and the receive half reads what
    /// the transport does not. The CONTROL is the transport's own receive, which finds nothing.
    /// Turned red by a receive that holds the device while it lends, or a join that leaves the
    /// transport receiving.
    #[test]
    fn a_datagram_sent_inside_the_split_receive_leaves_on_the_medium() {
        let medium = Arc::default();
        let GroupHalves {
            transport: mut group,
            receive: mut half,
        } = joined(
            &medium,
            "reth/02:00:00:00:00:01#whitelist=02:00:00:00:00:03",
        );
        medium.lock().expect("the medium").queued.push_back(
            frame(
                &RawEthHeader::new(OWN, [0x02, 0, 0, 0, 0, 0x03], DEFAULT_ETHTYPE, 0),
                b"ask",
            )
            .expect("a frame"),
        );
        let reply = put(0x25, b"demo/a");
        let mut answered = None;
        assert!(half.recv_with(&mut |bytes, _| {
            assert_eq!(bytes, b"ask");
            answered = Some(group.try_send_to_group(&reply));
        }));
        assert_eq!(answered, Some(GroupSend::Sent));
        assert_eq!(
            medium.lock().expect("the medium").sent.len(),
            1,
            "the reply left inside the read"
        );
        assert!(
            !group.recv_with(&mut |_, _| panic!("the transport receives nothing")),
            "CONTROL: the sending half reads nothing"
        );
    }

    /// The sending half of a group of one destination on `medium`.
    fn own_group(medium: &Arc<Mutex<Medium>>) -> RawEthGroup<Wire> {
        let group = parse_group_locator("reth/02:00:00:00:00:01", PairRule::OF_THE_BUILD)
            .expect("a group endpoint");
        let endpoint = group.raweth().expect("a reth endpoint").clone();
        RawEthGroup::new(Wire(Arc::clone(medium)), endpoint, UNSIZED)
            .expect("a group")
            .transport
    }

    /// What a group's link is opened over, kept by the test.
    #[derive(Default)]
    struct Kept(RefCell<Option<Box<Offer>>>);

    /// What sends a datagram to the group, and what was lost of it where it did not leave.
    type Offer = dyn Fn(&[u8]) -> Option<DatagramLoss>;

    impl OverGroup<()> for &Kept {
        fn stack(self, _socket: (), _group: SocketAddr) -> Result<(), LinkOpenError> {
            Err(LinkOpenError::Unsupported)
        }

        fn other<S: DatagramSocket + Send + Sync + 'static>(
            self,
            socket: S,
            group: SocketAddr,
        ) -> Result<(), LinkOpenError> {
            *self.0.borrow_mut() = Some(Box::new(move |bytes| {
                let refused = socket.send_to(group, bytes).err()?;
                S::lost_datagram(&refused)
            }));
            Ok(())
        }
    }

    /// The socket a group's link is opened over waits for a full device's room on a link that
    /// keeps nothing, as pico's send blocks, and answers at once that there was none on one that
    /// keeps the datagram. A group left opens no link. Turned red by a socket that drops the
    /// datagram of the first, or holds the sender of the second.
    #[test]
    fn a_full_device_is_waited_for_unless_the_link_holds() {
        for (holds, waits, loss, left) in [
            (false, 1, None, 1),
            (true, 0, Some(DatagramLoss::NoRoom), 0),
        ] {
            let medium: Arc<Mutex<Medium>> = Arc::default();
            let group = own_group(&medium);
            let over = Kept::default();
            group.open_link(holds, &over).expect("a link");
            let send = over.0.take().expect("a socket");
            medium.lock().expect("the medium").full = true;
            assert_eq!(send(b"datagram"), loss, "holds: {holds}");
            let medium = medium.lock().expect("the medium");
            assert_eq!((medium.waits, medium.sent.len()), (waits, left));
        }
        let mut group = own_group(&Arc::default());
        group.close();
        assert_eq!(
            group.open_link(false, &Kept::default()),
            Err(LinkOpenError::Unsupported)
        );
    }

    /// The last fragment of a chain that a full device did not take goes where the chain went when
    /// it is offered again.
    ///
    /// # Control
    ///
    /// The last fragment names no key: routed afresh, after its first offer ended the chain's
    /// route, it goes by the first entry and reds the assert.
    #[cfg(feature = "reassembly")]
    #[test]
    fn a_fragment_a_full_device_left_goes_where_its_chain_went() {
        let medium = Arc::default();
        let mut group = joined(&medium, MAPPED).transport;
        // Reliable fragments: the first with more to come, the last without.
        let first = put(0x66, b"demo/b/x");
        let last = alloc::vec![0x26, 0x01, 0xaa, 0xbb];
        assert_eq!(group.try_send_to_group(&first), GroupSend::Sent);
        medium.lock().expect("the medium").full = true;
        assert_eq!(group.try_send_to_group(&last), GroupSend::Full);
        medium.lock().expect("the medium").full = false;
        assert_eq!(group.try_send_to_group(&last), GroupSend::Sent);
        assert_eq!(destinations(&medium), [ENTRY_B, ENTRY_B]);
        // The chain ended: a put on a key no entry meets goes by the first entry.
        assert_eq!(
            group.try_send_to_group(&put(0x25, b"other")),
            GroupSend::Sent
        );
        assert_eq!(destinations(&medium), [ENTRY_B, ENTRY_B, ENTRY_A]);
    }
}

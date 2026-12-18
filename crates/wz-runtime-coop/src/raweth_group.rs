// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! A multicast group over raw Ethernet on this engine: the link zenoh-pico's raweth transport
//! runs a multicast session over (`vendor/zenoh-pico/src/transport/raweth/`), as a
//! [`GroupTransport`] the group drive loop steps as it steps a UDP group's.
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
//! [`RawethJoiner`]: crate::raweth_group::RawethJoiner
//! [`RethLocator::admit`]: wz_session_core::raweth_link::RethLocator::admit
//! [`RethLocator::frame_budget`]: wz_session_core::raweth_link::RethLocator::frame_budget
//! [`RethRoutes`]: wz_session_core::raweth_link::RethRoutes

use alloc::boxed::Box;
use alloc::rc::Rc;
use core::cell::RefCell;
use core::marker::PhantomData;
use core::net::SocketAddr;

use wz_session_core::byte_cells::ByteBuf;
use wz_session_core::group_locator::GroupLocator;
use wz_session_core::raweth_link::{frame_into, RethLocator, RethRoutes, MAX_ETH_FRAME_SIZE};

use crate::group_transport::{
    EitherGroup, GroupBuffer, GroupHalves, GroupJoiner, GroupOptions, GroupReceive, GroupRx,
    GroupSend, GroupTransport, RxBytes, SplitGroup,
};
use crate::session_drive::WaitOn;
use wz_session_core::transport_refusal::LinkOpenError;

/// One end of a raw Ethernet medium: whole frames written to and read from one interface.
pub trait RawEthDevice {
    /// Write one frame: [`GroupSend::Full`] when the device has no room for it now, which nothing
    /// was written to, and [`GroupSend::Failed`] when the host refused it otherwise.
    fn send_frame(&mut self, frame: &[u8]) -> GroupSend;

    /// Read the next frame into `buf`, cut to it, and say how long what was read is; `None` when
    /// no frame is queued.
    fn recv_frame(&mut self, buf: &mut [u8]) -> Option<usize>;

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
    type Device: RawEthDevice + 'static;

    /// The device bound to `interface`: [`LinkOpenError::Refused`] when the host does not open it
    /// (no such interface, no privilege for a raw socket), as pico's `_z_open_raweth` fails.
    fn open(&self, interface: &str) -> Result<Self::Device, LinkOpenError>;
}

/// A group over raw Ethernet, as its endpoint configures it, on a device `D`. The device is
/// shared by the half that sends and the half that receives, each borrowing it for one frame, so a
/// send made while a datagram the receive lent is read (a reply its reader answers) reaches it.
/// `L` is the buffer its session lends, which its receive half holds ([`GroupRx`]).
pub struct RawEthGroup<D, L: RxBytes = ByteBuf> {
    /// `None` once the group is left: it sends nothing after.
    device: Option<Rc<RefCell<D>>>,
    endpoint: RethLocator,
    routes: RethRoutes,
    /// What each frame is written into before it is sent.
    tx: Box<[u8]>,
    /// The buffer its receive half holds.
    rx: PhantomData<fn() -> L>,
}

/// The half of a [`RawEthGroup`] that receives: the device it shares with the half that sends,
/// and the buffer each frame is read into, a frame longer than it cut, and a cut frame does not
/// deframe, so a lent buffer shorter than a frame drops the frames it cannot hold.
pub struct RawEthReceive<D, L: RxBytes = ByteBuf> {
    /// `None` once the group is left: it reads nothing after.
    device: Option<Rc<RefCell<D>>>,
    endpoint: RethLocator,
    rx: GroupRx<Box<[u8]>, L>,
}

impl<D: RawEthDevice + 'static, L: RxBytes> RawEthGroup<D, L> {
    /// The group `endpoint` describes, on `device`, its two halves made apart, reading into what
    /// the session gave it: a buffer it lent, or one of the group's own of the length it sized or
    /// of the largest frame. `None` when the heap has no room for a buffer of the group's own.
    pub fn new(device: D, endpoint: RethLocator, rx: GroupBuffer<L>) -> Option<GroupHalves<Self>> {
        let rx = GroupRx::given(rx, MAX_ETH_FRAME_SIZE, |len| {
            crate::link_storage::zeroed_bytes(len).map(alloc::vec::Vec::into_boxed_slice)
        })?;
        let device = Rc::new(RefCell::new(device));
        Some(GroupHalves {
            receive: RawEthReceive {
                device: Some(Rc::clone(&device)),
                endpoint: endpoint.clone(),
                rx,
            },
            transport: Self {
                device: Some(device),
                endpoint,
                routes: RethRoutes::default(),
                tx: alloc::vec![0u8; MAX_ETH_FRAME_SIZE].into_boxed_slice(),
                rx: PhantomData,
            },
        })
    }
}

impl<D: RawEthDevice, L: RxBytes> RawEthReceive<D, L> {
    /// Lend the next frame of a source the whitelist names, as its member's datagram, to `f`. A
    /// frame of another protocol on the interface, or from a source the whitelist does not name, is
    /// read past. The device is let go of before `f` runs.
    fn receive(&mut self, f: &mut dyn FnMut(&[u8], SocketAddr)) -> bool {
        let Some(device) = self.device.as_ref() else {
            return false;
        };
        loop {
            let read = device.borrow_mut().recv_frame(self.rx.as_mut_slice());
            let Some(len) = read else {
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
impl<D: RawEthDevice + 'static, L: RxBytes> GroupTransport for RawEthGroup<D, L> {
    fn open(&mut self) -> bool {
        self.device.is_some()
    }

    fn close(&mut self) {
        self.device = None;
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
        let Some(device) = self.device.as_ref() else {
            return GroupSend::Failed;
        };
        // A datagram a full device did not take is offered again, and is routed then as if this
        // offer had not been: the last fragment of a chain ends the chain's route.
        let before = self.routes;
        let header = self
            .endpoint
            .header_for(self.routes.route(&self.endpoint, datagram));
        let Ok(len) = frame_into(&header, datagram, &mut self.tx) else {
            return GroupSend::Failed;
        };
        let sent = device
            .borrow_mut()
            .send_frame(self.tx.get(..len).unwrap_or_default());
        if sent == GroupSend::Full {
            self.routes = before;
        }
        sent
    }

    fn room_wait(&self) -> Option<WaitOn> {
        self.device
            .as_ref()
            .and_then(|device| device.borrow().room_wait())
    }

    // The half that receives is made apart ([`RawEthReceive`]): the half that sends reads nothing.
    fn recv_with(&mut self, _f: &mut dyn FnMut(&[u8], SocketAddr)) -> bool {
        false
    }

    fn frame_budget(&self) -> u16 {
        self.endpoint.frame_budget()
    }
}

impl<D: RawEthDevice + 'static, L: RxBytes> SplitGroup for RawEthGroup<D, L> {
    type Receive = RawEthReceive<D, L>;
}

impl<D: RawEthDevice, L: RxBytes> GroupReceive for RawEthReceive<D, L> {
    fn recv_with(&mut self, f: &mut dyn FnMut(&[u8], SocketAddr)) -> bool {
        self.receive(f)
    }

    fn input_wait(&self) -> Option<WaitOn> {
        self.device
            .as_ref()
            .and_then(|device| device.borrow().input_wait())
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
    ) -> Result<GroupHalves<Self::Transport>, LinkOpenError> {
        let Some(endpoint) = group.raweth() else {
            return self.inner.join(group, options, rx).map(GroupHalves::left);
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

    // A raw Ethernet group has no port another shares; the UDP groups are the wrapped joiner's.
    fn tells_groups_apart(&self) -> bool {
        self.inner.tells_groups_apart()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::group_transport::NoGroups;
    use alloc::collections::VecDeque;
    use alloc::rc::Rc;
    use alloc::string::String;
    use alloc::vec::Vec;
    use core::cell::RefCell;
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
        fn send_frame(&mut self, _frame: &[u8]) -> GroupSend {
            GroupSend::Sent
        }

        fn recv_frame(&mut self, _buf: &mut [u8]) -> Option<usize> {
            None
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

    /// The medium the devices share: the frames written to it, the frames queued to be read, and
    /// whether it is full and takes no more.
    #[derive(Default)]
    struct Medium {
        sent: Vec<Vec<u8>>,
        queued: VecDeque<Vec<u8>>,
        full: bool,
    }

    struct Wire(Rc<RefCell<Medium>>);

    impl RawEthDevice for Wire {
        fn send_frame(&mut self, frame: &[u8]) -> GroupSend {
            let mut medium = self.0.borrow_mut();
            if medium.full {
                return GroupSend::Full;
            }
            medium.sent.push(frame.to_vec());
            GroupSend::Sent
        }

        fn recv_frame(&mut self, buf: &mut [u8]) -> Option<usize> {
            let frame = self.0.borrow_mut().queued.pop_front()?;
            let len = frame.len().min(buf.len());
            buf.get_mut(..len)?.copy_from_slice(frame.get(..len)?);
            Some(len)
        }
    }

    /// Opens a [`Wire`] on the medium, and records the interface it was asked for; refuses the
    /// interface `down`.
    struct Opener {
        medium: Rc<RefCell<Medium>>,
        opened: RefCell<Vec<String>>,
    }

    impl RawEthOpen for Opener {
        type Device = Wire;

        fn open(&self, interface: &str) -> Result<Wire, LinkOpenError> {
            if interface == "down" {
                return Err(LinkOpenError::Refused);
            }
            self.opened.borrow_mut().push(String::from(interface));
            Ok(Wire(Rc::clone(&self.medium)))
        }
    }

    fn joiner(medium: &Rc<RefCell<Medium>>) -> RawethJoiner<NoGroups, Opener> {
        RawethJoiner::new(
            NoGroups,
            Opener {
                medium: Rc::clone(medium),
                opened: RefCell::default(),
            },
        )
    }

    /// The halves of the reth group `endpoint` names, joined on `medium`.
    fn joined(medium: &Rc<RefCell<Medium>>, endpoint: &str) -> GroupHalves<impl SplitGroup> {
        let group =
            parse_group_locator(endpoint, PairRule::OF_THE_BUILD).expect("a group endpoint");
        let mut joined = joiner(medium)
            .join(&group, GroupOptions::default(), UNSIZED)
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
    fn destinations(medium: &Rc<RefCell<Medium>>) -> Vec<[u8; 6]> {
        medium
            .borrow()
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
        let medium = Rc::default();
        let joiner = joiner(&medium);
        let reth = parse_group_locator("reth/02:00:00:00:00:01#iface=eth9", PairRule::OF_THE_BUILD)
            .expect("reth");
        let group = joiner
            .join(&reth, GroupOptions::default(), UNSIZED)
            .expect("a reth group joins")
            .transport;
        assert_eq!(joiner.raweth.opened.borrow().as_slice(), ["eth9"]);
        assert_eq!(group.frame_budget(), 1514 - 16);
        let udp = parse_group_locator("udp/224.0.0.224:7446", PairRule::OF_THE_BUILD).expect("udp");
        assert!(matches!(
            joiner.join(&udp, GroupOptions::default(), UNSIZED),
            Err(LinkOpenError::Unsupported)
        ));
        let down = parse_group_locator("reth/02:00:00:00:00:01#iface=down", PairRule::OF_THE_BUILD)
            .expect("reth");
        assert!(matches!(
            joiner.join(&down, GroupOptions::default(), UNSIZED),
            Err(LinkOpenError::Refused)
        ));
    }

    /// A `reth/` group that states a loopback is not joined, and no device is opened for it: a
    /// raw Ethernet group has no socket loopback to set. Red when the joiner opens the device
    /// and drops the statement.
    #[test]
    fn a_reth_group_that_states_a_loopback_is_not_joined() {
        let medium = Rc::default();
        let joiner = joiner(&medium);
        let reth = parse_group_locator("reth/02:00:00:00:00:01#iface=eth9", PairRule::OF_THE_BUILD)
            .expect("reth");
        let stated = GroupOptions {
            loopback: Some(wz_session_core::policy::MulticastLoopback::On),
        };
        assert!(matches!(
            joiner.join(&reth, stated, UNSIZED),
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
        let medium = Rc::default();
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
        let sent = medium.borrow().sent.first().cloned().expect("a frame");
        let (header, payload) = deframe(&sent).expect("a raweth frame");
        assert_eq!(
            (header.dmac, header.smac, header.vlan),
            (ENTRY_B, OWN, Some(5))
        );
        assert_eq!(payload, &datagram[..]);

        let from = |smac| {
            frame(&RawEthHeader::new(OWN, smac, DEFAULT_ETHTYPE, 0), b"hello").expect("a frame")
        };
        medium.borrow_mut().queued.extend([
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
        let medium = Rc::default();
        let GroupHalves {
            transport: mut group,
            receive: mut half,
        } = joined(
            &medium,
            "reth/02:00:00:00:00:01#whitelist=02:00:00:00:00:03",
        );
        medium.borrow_mut().queued.push_back(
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
            medium.borrow().sent.len(),
            1,
            "the reply left inside the read"
        );
        assert!(
            !group.recv_with(&mut |_, _| panic!("the transport receives nothing")),
            "CONTROL: the sending half reads nothing"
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
        let medium = Rc::default();
        let mut group = joined(&medium, MAPPED).transport;
        // Reliable fragments: the first with more to come, the last without.
        let first = put(0x66, b"demo/b/x");
        let last = alloc::vec![0x26, 0x01, 0xaa, 0xbb];
        assert_eq!(group.try_send_to_group(&first), GroupSend::Sent);
        medium.borrow_mut().full = true;
        assert_eq!(group.try_send_to_group(&last), GroupSend::Full);
        medium.borrow_mut().full = false;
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

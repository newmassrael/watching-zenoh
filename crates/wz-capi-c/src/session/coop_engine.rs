// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The cooperative engine's half of the session (`os-host`): the handle a session opens as, over
//! the host's sockets, and its open.
//!
//! The config is read into the plan by the door the engines share (`super::plan_of`), for what
//! this engine carries (`wz_capi_coop::open_plan::CoopBuild`), and made into the engine's config
//! by its factory (`PlannedOpen`) with the choices that are zenoh-c's. The session is opened on
//! the host's sockets and clock, and its read task starts with the open, as zenoh-c's runtime
//! drives a session from its open.

use wz_capi_coop::arena::ArenaRefused;
use wz_capi_coop::open_plan::{CoopBuild, CoopChoices, PlanNotOpened, PlannedOpen};
use wz_capi_coop::{ComposedLinks, CoopDrive, CoopEngine, OpenError};
use wz_open_plan::open_plan::{OpenPlan, OpenRefusal};
#[cfg(feature = "scout")]
use wz_open_plan::scouting_plan::ScoutingPlan;
use wz_open_plan::session_defaults::SessionDefaults;
use wz_session_core::publish_options::PublishOptions;
use wz_session_core::reply_acceptance::ReplyKeyDialect;
use wz_session_core::session_init_params::TxQueueConf;
#[cfg(feature = "scout")]
use wz_session_core::WhatAmI;

use super::{plan_of, refusal_code, take_config};
use crate::abi::{z_moved_config_t, z_owned_session_t, Handle};
use crate::config::ConfigState;
use crate::result::{ZResult, Z_EINVAL, Z_ENETWORK, Z_OK};

/// What the host gives the engine: its sockets as the session's links, the clock that times them
/// and the random source a zid is minted from. `tcp/` links, and `udp/` ones to dial where the
/// build dials them (`link-udp`): the doors that would carry another link are the tokio engine's
/// until they move onto the port.
#[cfg(not(windows))]
mod host {
    use wz_capi_coop::ComposedLinks;

    /// The host's sockets as the engine makes its links of them: without its datagram links in a
    /// build that dials no `udp/`, which refuses such an endpoint by its scheme.
    #[cfg(feature = "link-udp")]
    type Made = wz_runtime_posix::links::PosixLinks;
    #[cfg(not(feature = "link-udp"))]
    type Made = wz_runtime_posix::links::PosixStreamLinks;
    pub(super) type Clock = wz_runtime_posix::PosixClock;
    pub(super) type Entropy = wz_runtime_posix::PosixEntropy;
    /// The host's datagram socket a scout asks and listens on.
    #[cfg(feature = "scout")]
    pub(super) type Multicast = wz_runtime_posix::net::PosixUdpSocket;
    /// [`Made`], counted as the engine's sessions count the parts of a link.
    #[cfg(feature = "link-udp")]
    pub(super) type Counted = wz_runtime_posix::links::PosixLinks<wz_capi_coop::LinkCount>;
    #[cfg(not(feature = "link-udp"))]
    pub(super) type Counted = wz_runtime_posix::links::PosixStreamLinks<wz_capi_coop::LinkCount>;

    /// Links bound on every IPv4 interface of the host; a dial to an IPv6 locator binds the
    /// unspecified IPv6 address, so both families are reached.
    pub(super) fn links() -> <Counted as ComposedLinks>::Closed {
        Made::new(
            core::net::Ipv4Addr::UNSPECIFIED,
            wz_runtime_posix::stream::PosixTcpDial,
        )
        .counted_by::<wz_capi_coop::LinkCount>()
        .closed()
        .waited_by_owner()
    }

    pub(super) fn clock() -> Clock {
        wz_runtime_posix::PosixClock
    }

    pub(super) fn entropy() -> Entropy {
        wz_runtime_posix::PosixEntropy
    }
}

/// [`host`] on Windows: Winsock's sockets, the performance counter and the system's generator.
#[cfg(windows)]
mod host {
    use wz_capi_coop::ComposedLinks;

    /// See the POSIX host's.
    #[cfg(feature = "link-udp")]
    type Made = wz_runtime_posix::windows::links::WindowsLinks;
    #[cfg(not(feature = "link-udp"))]
    type Made = wz_runtime_posix::windows::links::WindowsStreamLinks;
    pub(super) type Clock = wz_runtime_posix::windows::WindowsClock;
    pub(super) type Entropy = wz_runtime_posix::windows::WindowsEntropy;
    /// See the POSIX host's.
    #[cfg(feature = "scout")]
    pub(super) type Multicast = wz_runtime_posix::windows::net::WindowsUdpSocket;
    /// See the POSIX host's.
    #[cfg(feature = "link-udp")]
    pub(super) type Counted =
        wz_runtime_posix::windows::links::WindowsLinks<wz_capi_coop::LinkCount>;
    #[cfg(not(feature = "link-udp"))]
    pub(super) type Counted =
        wz_runtime_posix::windows::links::WindowsStreamLinks<wz_capi_coop::LinkCount>;

    /// Links bound on every IPv4 interface of the host; a dial to an IPv6 locator binds the
    /// unspecified IPv6 address, so both families are reached.
    pub(super) fn links() -> <Counted as ComposedLinks>::Closed {
        Made::new(
            core::net::Ipv4Addr::UNSPECIFIED,
            wz_runtime_posix::windows::stream::WindowsTcpDial,
        )
        .counted_by::<wz_capi_coop::LinkCount>()
        .closed()
        .waited_by_owner()
    }

    pub(super) fn clock() -> Clock {
        wz_runtime_posix::windows::WindowsClock
    }

    pub(super) fn entropy() -> Entropy {
        wz_runtime_posix::windows::WindowsEntropy
    }
}

/// The links a session of this ABI reads, as the engine composes the host's.
type Links = <host::Counted as ComposedLinks>::Closed;

/// The engine a session's doors reach it through, as the port's `SessionEngine`: the cooperative
/// engine itself, each call to it resolved when the build is made, so no table of its functions is
/// made and the operations the build never calls are not linked.
pub(crate) type Engine = CoopEngine<Links, host::Clock>;

/// A count of the session's engine: what an entity declared on the session holds, so the engine
/// and the arena it lies in stand while the entity does.
pub(crate) type EngineHold = wz_capi_coop::EngineHold<Engine>;

/// The longest the read task waits for a link to have something to read before it steps the
/// session, in milliseconds: it returns as soon as something is there, so the bound paces only
/// the steps of a session with nothing to read. zenoh-c states no such wait (its runtime is
/// woken by its links and timers); this is the cooperative engine's own, the one its tests and
/// zenoh-pico's socket timeout run with.
const READ_WAIT_MS: u32 = 100;

/// What the slot of a session holds: the engine's drive of the session, which closes it when it
/// is dropped.
pub(crate) struct SessionHandle {
    drive: CoopDrive<Links, host::Clock>,
    /// What the session applies itself above its links, as its open compiled it from the
    /// configuration: the QoS `qos/publication` gives each key.
    defaults: SessionDefaults,
}

impl SessionHandle {
    /// Stop the session's read task and close its links. Closing a closed session is no error.
    pub(crate) fn close(&self) {
        self.drive.close();
    }

    /// Whether [`Self::close`] has run.
    pub(crate) fn is_closed(&self) -> bool {
        self.drive.is_closed()
    }

    /// A count of the session's engine, which every declaration of an entity goes through and
    /// the entity keeps.
    pub(crate) fn engine(&self) -> EngineHold {
        self.drive.engine_hold().clone()
    }

    /// The session's engine, borrowed for the length of one call: what a put door publishes
    /// through, with no count taken.
    pub(crate) fn engine_ref(&self) -> &Engine {
        self.drive.engine_ref()
    }

    /// The identity the session announces, as the 16 bytes of `z_id_t`.
    pub(crate) fn zid(&self) -> [u8; 16] {
        self.drive.zid()
    }

    /// The session's node clock: this build's engine holds none (`wz-capi-coop/node-clock` is
    /// off), so a program that asks for the time is given the system time with the session's id,
    /// upstream's arm for a node that holds no clock.
    pub(crate) fn node_hlc(&self) -> wz_node_time::node_clock::NodeHlc {
        wz_node_time::node_clock::NodeHlc::disabled()
    }

    /// The id and the announced role of every established peer, the role in its 2-bit wire form
    /// (0 router, 1 peer, 2 client), read through the port.
    pub(crate) fn peer_identities(&self) -> Vec<(Vec<u8>, u8)> {
        let mut peers = Vec::new();
        wz_capi_port::each_peer(self.engine_ref(), |peer| {
            peers.push((peer.zid.as_slice().to_vec(), peer.whatami));
        });
        peers
    }

    /// `options` of a publication on `keyexpr`, with the QoS `qos/publication` gives that key
    /// written over them: what `z_put`, `z_delete` and `z_declare_publisher` publish with, as
    /// upstream's session overwrites the QoS of each of the three.
    pub(crate) fn publication_options<'a>(
        &self,
        keyexpr: &str,
        options: PublishOptions<'a>,
    ) -> PublishOptions<'a> {
        self.defaults.publication_qos.apply(keyexpr, options)
    }
}

/// Open a session over the cooperative engine from the config `z_open` was handed.
///
/// # Safety
/// As `z_open`.
pub(super) unsafe fn open(this_: *mut z_owned_session_t, config: *mut z_moved_config_t) -> ZResult {
    // SAFETY: the caller's contract, delegated.
    let cfg = match unsafe { take_config(this_, config) } {
        Ok(cfg) => cfg,
        Err(code) => return code,
    };
    match open_config(cfg) {
        Ok(session) => {
            let handle = Box::into_raw(Box::new(session)) as Handle;
            // SAFETY: the caller's contract.
            unsafe { *this_ = z_owned_session_t::from_handle(handle) };
            Z_OK
        }
        Err(refused) => refused.code(),
    }
}

/// What a client's lookup scouts with: the plan's scouting, for a client that has no endpoint to
/// dial and looks for a node, as zenoh's client does (`zenoh/src/net/runtime/orchestrator.rs` @
/// `if listen || peers.is_empty() {`); `None` for every other open, which dials what it states.
#[cfg(feature = "scout")]
fn lookup_of(plan: &OpenPlan) -> Option<ScoutingPlan> {
    plan.scouting.clone().filter(|scouting| {
        plan.role == WhatAmI::Client && plan.connect.is_empty() && scouting.scouts()
    })
}

/// A client's lookup: scouting for the first node it can open a session to.
#[cfg(feature = "scout")]
mod lookup {
    use wz_capi_port::ScoutAsk;
    use wz_open_plan::scouting_plan::ScoutingPlan;
    use wz_session_core::policy::SessionPolicy;
    use wz_session_core::scouting_host::ScoutedHello;

    use super::{open_planned, plan_of, CoopBuild, NotOpened, SessionHandle};
    use crate::config::ConfigState;

    /// Scout as `scouting` says, under `policy`, and open a session to the first node that
    /// answers and can be opened to, through the first of its locators that reaches it, as
    /// zenoh's `connect_first` does (`zenoh/src/net/runtime/orchestrator.rs` @
    /// `if self.connect(&hello.zid, &hello.locators).await {`); a node none of whose locators
    /// opens, or that turns out to be another node than the one that answered, is passed over and
    /// the lookup goes on. A lookup that outlives `scouting/timeout` fails the open, as zenoh's
    /// does, as a session that could not be established.
    pub(super) fn open_first(
        cfg: &ConfigState,
        scouting: &ScoutingPlan,
        policy: &SessionPolicy,
    ) -> Result<SessionHandle, NotOpened> {
        let ask = ScoutAsk::under(
            (scouting.group, scouting.port),
            scouting.what(),
            None,
            u64::try_from(scouting.timeout.as_millis()).unwrap_or(u64::MAX),
            policy,
        );
        let mut opened = None;
        super::survey(ask, crate::scout::sockets_of(scouting, policy), |hello| {
            opened = open_to(cfg, hello);
            opened.is_none()
        });
        opened.ok_or(NotOpened::NoneFound)
    }

    /// The session `cfg` states, opened to the node `hello` names over its locators, or `None`
    /// when none reaches it.
    pub(super) fn open_to(cfg: &ConfigState, hello: &ScoutedHello) -> Option<SessionHandle> {
        if hello.locators.is_empty() {
            return None;
        }
        let mut plan = plan_of::<CoopBuild>(cfg).ok()?;
        plan.connect = hello.locators.clone();
        let session = open_planned(plan).ok()?;
        // zenoh opens to a scouted node expecting its zid, and closes a link another node
        // answers (`open_transport_unicast_with_zid`); this session closes as it is dropped.
        session
            .peer_identities()
            .iter()
            .any(|(zid, _)| zid.as_slice() == hello.zid.as_slice())
            .then_some(session)
    }
}

/// The bytes a scout reads each datagram into: the most one UDP datagram carries.
#[cfg(feature = "scout")]
const SCOUT_DATAGRAM_BYTES: usize = 65_535;

/// Scout as `ask` says over the host's sockets and clock, lending each Hello to `each` until it
/// declines or the budget passes: zenoh's scout (`wz_capi_coop::scout::survey`), which
/// `z_scout` and a client's lookup both run.
#[cfg(feature = "scout")]
pub(crate) fn survey(
    ask: wz_capi_port::ScoutAsk,
    sockets: wz_capi_coop::scout::AskSockets<'_>,
    each: impl FnMut(&wz_session_core::scouting_host::ScoutedHello) -> bool,
) {
    let mut buffer = vec![0u8; SCOUT_DATAGRAM_BYTES];
    wz_capi_coop::scout::survey::<host::Multicast, _>(
        &host::clock(),
        ask,
        sockets,
        &mut buffer,
        each,
    );
}

/// Why the open of a config made no session.
#[derive(Debug)]
enum NotOpened {
    /// The reading of the document refused it, by its key.
    Read(OpenRefusal),
    /// The engine's factory would not make the plan into its config.
    Planned(PlanNotOpened),
    /// The engine refused the open.
    Engine(OpenError),
    /// The session's read task did not start.
    ReadTask,
    /// A client's lookup found no node it could open a session to within `scouting/timeout`.
    #[cfg(feature = "scout")]
    NoneFound,
}

impl NotOpened {
    /// The refusal in zenoh-c's two codes, as the tokio engine's are: a session that could not be
    /// established (no endpoint, none reached, a port or a group not opened, what the host would
    /// not give it to run on, a read task that did not start) is `Z_ENETWORK`, and a setting the
    /// open cannot honour (a key the engine does not carry, a zid, a width, a limit, a key form,
    /// the engine's transport, a clock) is `Z_EINVAL`. The engine's settings are the rest of its
    /// refusals, so a refusal it adds for a setting is one too.
    fn code(&self) -> ZResult {
        match self {
            Self::Read(refusal) | Self::Planned(PlanNotOpened::Refused(refusal)) => {
                refusal_code(*refusal)
            }
            // A capability the document asks of the links and this build does not carry is a
            // setting the open cannot honour, refused before anything is dialled.
            Self::Planned(PlanNotOpened::Arena(_) | PlanNotOpened::NotInBuild(_)) => Z_EINVAL,
            Self::Engine(
                OpenError::NoEndpoint
                | OpenError::Listen(_)
                | OpenError::Group(_)
                | OpenError::Unreachable(_)
                | OpenError::PartialConnectivity
                | OpenError::EntropyUnavailable
                | OpenError::NoTask(_)
                | OpenError::NoEngineRow
                | OpenError::HeapRefused,
            )
            | Self::ReadTask => Z_ENETWORK,
            #[cfg(feature = "scout")]
            Self::NoneFound => Z_ENETWORK,
            Self::Engine(OpenError::Arena(ArenaRefused::Limit { .. })) => Z_EINVAL,
            Self::Engine(OpenError::Arena(_)) => Z_ENETWORK,
            Self::Engine(_) => Z_EINVAL,
        }
    }
}

/// Open the session `cfg` states: everything the document decides, and every refusal, before
/// anything is bound or dialled. A client with no endpoint to dial that scouts opens to the first
/// node it finds (`scout`).
fn open_config(cfg: Box<ConfigState>) -> Result<SessionHandle, NotOpened> {
    let plan = plan_of::<CoopBuild>(&cfg).map_err(NotOpened::Read)?;
    plan.admit_process_limits().map_err(NotOpened::Read)?;
    #[cfg(feature = "scout")]
    if let Some(scouting) = lookup_of(&plan) {
        return lookup::open_first(&cfg, &scouting, &plan.session_policy);
    }
    drop(cfg);
    open_planned(plan)
}

/// Open the session `plan` states over the host.
fn open_planned(plan: OpenPlan) -> Result<SessionHandle, NotOpened> {
    let choices = CoopChoices {
        // zenoh's own bounded queue and waits: the plan's snapshots, as the tokio engine's open
        // takes them.
        tx_queue: TxQueueConf::of_snapshot(&plan.session_policy, &plan.session_limits),
        idle_wait_ms: READ_WAIT_MS,
        // zenoh-c's peer ends what it sends a new peer with the initial interest's Final.
        initial_interest: true,
        reply_keys: ReplyKeyDialect::Zenoh,
        // zenoh's session answers its own liveliness gets with its own tokens, as the tokio
        // engine's open states it; a build without the get has no snapshot to answer.
        #[cfg(feature = "liveliness-get")]
        liveliness_to_self: Some(wz_capi_coop::LivelinessToSelf),
        #[cfg(not(feature = "liveliness-get"))]
        liveliness_to_self: None,
        // The session runs on the host's clock, which no program moves.
        clock_moves: None,
    };
    let PlannedOpen {
        config,
        policy,
        session: defaults,
    } = PlannedOpen::of(plan, choices).map_err(NotOpened::Planned)?;
    let engine = CoopEngine::open_with_policy(
        host::links(),
        host::clock(),
        host::entropy(),
        config,
        policy,
    )
    .map_err(NotOpened::Engine)?;
    let drive = CoopEngine::into_drive(engine);
    // zenoh-c's runtime drives a session from its open: a session whose read task cannot start
    // is one that could not be established, and is closed as the drive drops.
    drive.start_read_task().map_err(|_| NotOpened::ReadTask)?;
    Ok(SessionHandle { drive, defaults })
}

#[cfg(test)]
mod tests {
    use std::ffi::CString;

    use super::*;
    use crate::abi::z_owned_config_t;
    use crate::config::{z_config_default, z_config_drop};
    use crate::result::Z_ENULL;
    use crate::session::{z_open, z_session_drop, z_session_is_closed, z_session_loan};

    /// A config that states each of `entries`, a key and its JSON5 value.
    fn stating(entries: &[(&str, &str)]) -> Box<ConfigState> {
        let mut cfg = ConfigState::default();
        for (key, value) in entries {
            let value = wz_session_core::json5::parse(value).expect("a JSON5 value");
            cfg.insert_value(key, value);
        }
        Box::new(cfg)
    }

    /// A port of the loopback nobody listens on: bound, read and let go.
    fn refused_port() -> u16 {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").expect("a loopback port");
        listener.local_addr().expect("its address").port()
    }

    /// A client of zenoh's default document (`z_config_default`, its batch zenoh's own) whose one
    /// endpoint refuses its dial is a session that could not be established: the engine dialled
    /// it and reached nothing. Turned red by a build whose links hold less than the document's
    /// batch (the open is refused before it dials), and by an open that answers without a link.
    #[test]
    fn a_client_of_the_default_document_whose_endpoint_refuses_it_opens_nothing() {
        let endpoint = CString::new(format!("[\"tcp/127.0.0.1:{}\"]", refused_port())).unwrap();
        let (mode, client) = (
            CString::new("mode").unwrap(),
            CString::new("\"client\"").unwrap(),
        );
        let connect = CString::new("connect/endpoints").unwrap();
        // SAFETY: the pointers are locals of the test's; the config is taken by `take_config`.
        let cfg = unsafe {
            let mut cfg: z_owned_config_t = std::mem::zeroed();
            assert_eq!(z_config_default(&mut cfg), Z_OK);
            for (key, value) in [(&mode, &client), (&connect, &endpoint)] {
                assert_eq!(
                    crate::config::zc_config_insert_json5(
                        crate::config::z_config_loan_mut(&mut cfg),
                        key.as_ptr(),
                        value.as_ptr()
                    ),
                    Z_OK
                );
            }
            let mut session: z_owned_session_t = std::mem::zeroed();
            crate::session::take_config(
                &mut session,
                (&mut cfg as *mut z_owned_config_t).cast::<z_moved_config_t>(),
            )
            .expect("the config is taken")
        };
        let refused = open_config(cfg).err();
        assert!(
            matches!(refused, Some(NotOpened::Engine(OpenError::Unreachable(_)))),
            "{refused:?}"
        );
        assert_eq!(refused.map(|refused| refused.code()), Some(Z_ENETWORK));
    }

    /// A config this engine refuses by its key fails the open before anything is dialled: a peer
    /// in a build that does not listen, and a client with nothing to dial. Turned red by an open
    /// that dials as a client what it was told is a peer.
    #[test]
    fn a_config_the_engine_does_not_carry_is_refused_by_its_key() {
        use wz_open_plan::open_plan::EngineBuild;

        let peer = open_config(stating(&[
            ("mode", "\"peer\""),
            ("listen/endpoints", "[\"tcp/127.0.0.1:0\"]"),
        ]));
        // The test build's engine listens (the dev-dependency's `listen`), the library's does not:
        // the refusal is read where the build does not carry the role.
        if CoopBuild::CARRIES.peer {
            assert!(peer.is_ok(), "{:?}", peer.err());
        } else {
            let peer = peer.err();
            assert!(
                matches!(peer, Some(NotOpened::Read(OpenRefusal::RoleNotInBuild))),
                "{peer:?}"
            );
            assert_eq!(peer.map(|refused| refused.code()), Some(Z_EINVAL));
        }
        let nothing = open_config(stating(&[
            ("mode", "\"client\""),
            ("scouting/multicast/enabled", "false"),
        ]))
        .err();
        assert!(
            matches!(nothing, Some(NotOpened::Read(OpenRefusal::NothingToDial))),
            "{nothing:?}"
        );
        assert_eq!(nothing.map(|refused| refused.code()), Some(Z_ENETWORK));
    }

    /// Only a client with no endpoint to dial looks for a node, and only where it scouts: one that
    /// states an endpoint dials it, a peer listens, and a client whose scouting is off has nothing
    /// to dial. Turned red by a lookup run for an open that states where to go.
    #[cfg(feature = "scout")]
    #[test]
    fn only_a_client_with_nothing_to_dial_looks_for_a_node() {
        let planned = |entries: &[(&str, &str)]| {
            plan_of::<CoopBuild>(&stating(entries)).expect("the document plans")
        };
        assert!(lookup_of(&planned(&[("mode", "\"client\"")])).is_some());
        assert!(lookup_of(&planned(&[
            ("mode", "\"client\""),
            ("connect/endpoints", "[\"tcp/127.0.0.1:7447\"]"),
        ]))
        .is_none());
        assert!(lookup_of(&planned(&[
            ("mode", "\"peer\""),
            ("listen/endpoints", "[\"tcp/127.0.0.1:0\"]"),
        ]))
        .is_none());
        assert!(plan_of::<CoopBuild>(&stating(&[
            ("mode", "\"client\""),
            ("scouting/multicast/enabled", "false"),
        ]))
        .is_err());
    }

    /// A client's lookup opens to the node that answered only through a locator that reaches that
    /// node: a Hello naming the node at the locator opens a session to it, one naming another
    /// node is passed over and the session it opened closed, and one with no locator opens
    /// nothing. Turned red by a lookup that opened to whoever answered at the locator.
    #[cfg(feature = "scout")]
    #[test]
    fn a_lookup_opens_to_the_node_that_answered_and_to_no_other() {
        use wz_session_core::scouting_host::ScoutedHello;
        use wz_session_core::session_zid::SessionZid;

        let endpoint = format!(
            "tcp/127.0.0.1:{}",
            wz_runtime_tokio_test_support::free_port()
        );
        let listed = format!("[\"{endpoint}\"]");
        // SAFETY: the session is a local of the test's, dropped by move.
        let (code, mut peer) = unsafe {
            open_stating(&[
                ("mode", "\"peer\"".to_owned()),
                ("listen/endpoints", listed.clone()),
            ])
        };
        assert_eq!(code, Z_OK, "the peer listens");
        // The peer's zid as a session that reaches it reads it, the form a Hello names it in.
        let zid = open_config(stating(&[
            ("mode", "\"client\""),
            ("connect/endpoints", listed.as_str()),
        ]))
        .expect("CONTROL: a client reaches the peer at its endpoint")
        .peer_identities()
        .first()
        .expect("one peer")
        .0
        .clone();
        let mut other = zid.clone();
        if let Some(last) = other.last_mut() {
            *last ^= 0x01;
        }
        let hello = |zid: &[u8], locators: Vec<String>| ScoutedHello {
            version: 0x09,
            whatami: None,
            zid: SessionZid::new(zid).expect("a zid"),
            locators,
        };
        let cfg = stating(&[("mode", "\"client\"")]);
        assert!(
            lookup::open_to(&cfg, &hello(&other, vec![endpoint.clone()])).is_none(),
            "another node answers at the locator"
        );
        assert!(
            lookup::open_to(&cfg, &hello(&zid, Vec::new())).is_none(),
            "no locator to open to"
        );
        let found = lookup::open_to(&cfg, &hello(&zid, vec![endpoint]))
            .expect("the node that answered is opened to");
        assert_eq!(found.peer_identities().len(), 1);
        drop(found);
        // SAFETY: the session is the test's own, dropped once.
        unsafe {
            z_session_drop(
                (&mut peer as *mut z_owned_session_t).cast::<crate::abi::z_moved_session_t>(),
            )
        };
    }

    /// A client's lookup that finds nobody within `scouting/timeout` fails its open as a session
    /// that could not be established, once the timeout has passed. Turned red by a lookup that
    /// gave up early or opened a session to nothing.
    #[cfg(feature = "scout")]
    #[test]
    fn a_lookup_that_finds_nobody_fails_the_open_after_the_timeout() {
        let started = std::time::Instant::now();
        let refused = open_config(stating(&[
            ("mode", "\"client\""),
            ("scouting/multicast/address", "\"239.255.77.32:7532\""),
            ("scouting/timeout", "200"),
        ]))
        .err();
        let took = started.elapsed();
        assert!(matches!(refused, Some(NotOpened::NoneFound)), "{refused:?}");
        assert_eq!(refused.map(|refused| refused.code()), Some(Z_ENETWORK));
        assert!(
            took >= std::time::Duration::from_millis(199),
            "gave up after {took:?}"
        );
    }

    /// Through the door: a refused open leaves the slot a gravestone, which reads as closed and
    /// drops as nothing, and no slot or no config is `Z_ENULL` with the config left to its
    /// owner. Turned red by a handle written for a session that was not opened.
    #[test]
    fn a_refused_open_leaves_a_gravestone_and_a_missing_slot_is_null() {
        // SAFETY: the pointers are null or locals of the test's.
        unsafe {
            let mut cfg: z_owned_config_t = std::mem::zeroed();
            assert_eq!(z_config_default(&mut cfg), Z_OK);
            let mode = CString::new("mode").unwrap();
            let peer = CString::new("\"peer\"").unwrap();
            assert_eq!(
                crate::config::zc_config_insert_json5(
                    crate::config::z_config_loan_mut(&mut cfg),
                    mode.as_ptr(),
                    peer.as_ptr()
                ),
                Z_OK
            );
            let mut session: z_owned_session_t = std::mem::zeroed();
            let code = z_open(
                &mut session,
                (&mut cfg as *mut z_owned_config_t).cast::<z_moved_config_t>(),
                std::ptr::null(),
            );
            assert_eq!(code, Z_EINVAL);
            assert!(session.handle.is_null(), "a gravestone");
            assert!(cfg.handle.is_null(), "the config was taken");
            assert!(z_session_is_closed(z_session_loan(&session)));
            z_session_drop((&mut session as *mut z_owned_session_t).cast());
            assert_eq!(
                z_open(&mut session, std::ptr::null_mut(), std::ptr::null()),
                Z_ENULL
            );
            assert_eq!(z_config_default(&mut cfg), Z_OK);
            assert_eq!(
                z_open(
                    std::ptr::null_mut(),
                    (&mut cfg as *mut z_owned_config_t).cast::<z_moved_config_t>(),
                    std::ptr::null(),
                ),
                Z_ENULL
            );
            assert!(!cfg.handle.is_null(), "the config is not taken");
            z_config_drop((&mut cfg as *mut z_owned_config_t).cast());
        }
    }

    /// The engine's refusals in zenoh-c's two codes: an open that could not be established is
    /// `Z_ENETWORK`, a setting it cannot honour `Z_EINVAL`. Turned red by a mapping that swaps
    /// the two.
    #[test]
    fn the_engines_refusals_are_zenoh_cs_two_codes() {
        assert_eq!(NotOpened::Engine(OpenError::NoEndpoint).code(), Z_ENETWORK);
        assert_eq!(
            NotOpened::Engine(OpenError::PartialConnectivity).code(),
            Z_ENETWORK
        );
        assert_eq!(NotOpened::Engine(OpenError::HeapRefused).code(), Z_ENETWORK);
        assert_eq!(NotOpened::ReadTask.code(), Z_ENETWORK);
        assert_eq!(
            NotOpened::Engine(OpenError::KeyIdsOverLimit {
                stated: 2,
                limit: 1
            })
            .code(),
            Z_EINVAL
        );
        assert_eq!(
            NotOpened::Planned(PlanNotOpened::Refused(OpenRefusal::NothingToDial)).code(),
            Z_ENETWORK
        );
        assert_eq!(
            NotOpened::Planned(PlanNotOpened::NotInBuild(
                wz_session_core::transport_mode::UnsupportedCapability {
                    capability: "compression",
                    feature: "transport-compression",
                }
            ))
            .code(),
            Z_EINVAL
        );
    }

    /// A closure context that counts how often its `drop` ran.
    unsafe extern "C" fn count_drop(context: *mut std::ffi::c_void) {
        // SAFETY: every context handed to this is a live `AtomicUsize` of the test's.
        unsafe { &*(context as *const std::sync::atomic::AtomicUsize) }
            .fetch_add(1, std::sync::atomic::Ordering::SeqCst);
    }

    unsafe extern "C" fn no_sample(
        _sample: *const crate::abi::z_loaned_sample_t,
        _context: *mut std::ffi::c_void,
    ) {
    }

    /// The publication and subscription doors reach a session through the port, and answer
    /// `Z_ENULL` for one that is not there with nothing declared and what they were moved let go
    /// of: the payload taken, the closure's `drop` run once, the publisher and the subscriber left
    /// in their gravestone state. Turned red by a door the cooperative build does not hold, one
    /// that reads the slot of a session that is not there, or one that keeps a moved value.
    #[test]
    fn the_pubsub_doors_answer_a_session_that_is_not_there() {
        use crate::abi::{
            z_moved_bytes_t, z_moved_closure_sample_t, z_owned_bytes_t, z_owned_closure_sample_t,
            z_owned_publisher_t, z_owned_subscriber_t, z_view_keyexpr_t,
        };
        use crate::bytes::{z_bytes_copy_from_str, z_internal_bytes_check};
        use crate::keyexpr::{z_view_keyexpr_from_str, z_view_keyexpr_loan};
        use crate::publisher::{z_declare_publisher, z_internal_publisher_check};
        use crate::put::{z_delete, z_put};
        use crate::sub::{z_closure_sample, z_declare_subscriber, z_internal_subscriber_check};

        let dropped = std::sync::atomic::AtomicUsize::new(0);
        // SAFETY: the pointers are null or locals of the test's, live for every call.
        unsafe {
            let session: z_owned_session_t = std::mem::zeroed();
            let loaned = z_session_loan(&session);
            let key = CString::new("wz/coop/doors").unwrap();
            let mut view: z_view_keyexpr_t = std::mem::zeroed();
            assert_eq!(z_view_keyexpr_from_str(&mut view, key.as_ptr()), Z_OK);
            let ke = z_view_keyexpr_loan(&view);

            let mut publisher: z_owned_publisher_t = std::mem::zeroed();
            assert_eq!(
                z_declare_publisher(loaned, &mut publisher, ke, std::ptr::null_mut()),
                Z_ENULL
            );
            assert!(!z_internal_publisher_check(&publisher), "a gravestone");

            let text = CString::new("payload").unwrap();
            let mut payload: z_owned_bytes_t = std::mem::zeroed();
            assert_eq!(z_bytes_copy_from_str(&mut payload, text.as_ptr()), Z_OK);
            assert_eq!(
                z_put(
                    loaned,
                    ke,
                    (&mut payload as *mut z_owned_bytes_t).cast::<z_moved_bytes_t>(),
                    std::ptr::null_mut(),
                ),
                Z_ENULL
            );
            assert!(!z_internal_bytes_check(&payload), "the payload was taken");
            assert_eq!(z_delete(loaned, ke, std::ptr::null_mut()), Z_ENULL);

            let mut closure: z_owned_closure_sample_t = std::mem::zeroed();
            z_closure_sample(
                &mut closure,
                Some(no_sample),
                Some(count_drop),
                (&dropped as *const std::sync::atomic::AtomicUsize)
                    .cast_mut()
                    .cast(),
            );
            let mut subscriber: z_owned_subscriber_t = std::mem::zeroed();
            assert_eq!(
                z_declare_subscriber(
                    loaned,
                    &mut subscriber,
                    ke,
                    (&mut closure as *mut z_owned_closure_sample_t)
                        .cast::<z_moved_closure_sample_t>(),
                    std::ptr::null_mut(),
                ),
                Z_ENULL
            );
            assert!(!z_internal_subscriber_check(&subscriber), "a gravestone");
            assert_eq!(
                dropped.load(std::sync::atomic::Ordering::SeqCst),
                1,
                "the closure was let go of once"
            );
        }
    }

    /// The session's information doors answer a session that is not there as zenoh-c does: no
    /// id, `Z_ENULL` for the time and for the peers, the time written empty and the peers' closure
    /// let go of once. Turned red by a door the cooperative build does not hold, or one that keeps
    /// the closure it was moved.
    #[test]
    fn the_info_doors_answer_a_session_that_is_not_there() {
        use crate::timestamp::{z_timestamp_new, z_timestamp_t};
        use crate::zid::{
            z_closure_zid, z_info_peers_zid, z_info_routers_zid, z_info_zid, z_moved_closure_zid_t,
            z_owned_closure_zid_t,
        };

        let dropped = std::sync::atomic::AtomicUsize::new(0);
        // SAFETY: the pointers are locals of the test's, live for every call.
        unsafe {
            let session: z_owned_session_t = std::mem::zeroed();
            let loaned = z_session_loan(&session);
            assert_eq!(z_info_zid(loaned).id, [0u8; 16]);

            let mut stamp = z_timestamp_t {
                _time: 7,
                _id: [7; 16],
            };
            assert_eq!(z_timestamp_new(&mut stamp, loaned), Z_ENULL);
            assert_eq!((stamp._time, stamp._id), (0, [0; 16]), "written empty");

            for enumerate in [z_info_peers_zid, z_info_routers_zid] {
                let mut closure: z_owned_closure_zid_t = std::mem::zeroed();
                z_closure_zid(
                    &mut closure,
                    None,
                    Some(count_drop),
                    (&dropped as *const std::sync::atomic::AtomicUsize)
                        .cast_mut()
                        .cast(),
                );
                assert_eq!(
                    enumerate(
                        loaned,
                        (&mut closure as *mut z_owned_closure_zid_t)
                            .cast::<z_moved_closure_zid_t>(),
                    ),
                    Z_ENULL
                );
            }
            assert_eq!(dropped.load(std::sync::atomic::Ordering::SeqCst), 2);
        }
    }

    /// A session of the cooperative engine opened by `z_open` from a config stating `entries`,
    /// with the batch this build's links hold, and the code the open answered.
    unsafe fn open_stating(entries: &[(&str, String)]) -> (ZResult, z_owned_session_t) {
        let batch = wz_session_core::limits::SessionLimits::defaults()
            .pico_unicast_batch_bytes()
            .to_string();
        // SAFETY: the config and the session are locals of this function, handed on by move.
        unsafe {
            let mut cfg: z_owned_config_t = std::mem::zeroed();
            assert_eq!(z_config_default(&mut cfg), Z_OK);
            let mut stated = entries.to_vec();
            stated.push(("transport/link/tx/batch_size", batch));
            for (key, value) in &stated {
                let key = CString::new(*key).unwrap();
                let value = CString::new(value.as_str()).unwrap();
                assert_eq!(
                    crate::config::zc_config_insert_json5(
                        crate::config::z_config_loan_mut(&mut cfg),
                        key.as_ptr(),
                        value.as_ptr()
                    ),
                    Z_OK
                );
            }
            let mut session: z_owned_session_t = std::mem::zeroed();
            let code = z_open(
                &mut session,
                (&mut cfg as *mut z_owned_config_t).cast::<z_moved_config_t>(),
                std::ptr::null(),
            );
            (code, session)
        }
    }

    /// How many samples a subscriber's closure was handed, and how many bytes the last carried.
    #[derive(Default)]
    struct Heard {
        samples: std::sync::atomic::AtomicUsize,
        bytes: std::sync::atomic::AtomicUsize,
    }

    unsafe extern "C" fn hear(
        sample: *const crate::abi::z_loaned_sample_t,
        context: *mut std::ffi::c_void,
    ) {
        // SAFETY: the context is a leaked `Heard` of the test's; the sample is the door's, live
        // for this call.
        unsafe {
            let heard = &*(context as *const Heard);
            let len = crate::bytes::z_bytes_len(crate::sample::z_sample_payload(sample));
            heard.bytes.store(len, std::sync::atomic::Ordering::SeqCst);
            heard
                .samples
                .fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        }
    }

    /// A subscriber of `key` on `session` whose samples `heard` counts.
    unsafe fn subscribe(
        session: &z_owned_session_t,
        key: *const crate::abi::z_loaned_keyexpr_t,
        heard: &'static Heard,
    ) -> crate::abi::z_owned_subscriber_t {
        use crate::abi::{z_moved_closure_sample_t, z_owned_closure_sample_t};
        // SAFETY: the closure and the subscriber are locals handed on; the context is 'static.
        unsafe {
            let mut closure: z_owned_closure_sample_t = std::mem::zeroed();
            crate::sub::z_closure_sample(
                &mut closure,
                Some(hear),
                None,
                (heard as *const Heard).cast_mut().cast(),
            );
            let mut subscriber: crate::abi::z_owned_subscriber_t = std::mem::zeroed();
            assert_eq!(
                crate::sub::z_declare_subscriber(
                    z_session_loan(session),
                    &mut subscriber,
                    key,
                    (&mut closure as *mut z_owned_closure_sample_t)
                        .cast::<z_moved_closure_sample_t>(),
                    std::ptr::null_mut(),
                ),
                Z_OK
            );
            subscriber
        }
    }

    /// A payload of `len` bytes, moved into the door it is handed to.
    fn payload_of(len: usize) -> crate::abi::z_owned_bytes_t {
        let text = CString::new("p".repeat(len)).unwrap();
        // SAFETY: the payload is a local, the text NUL-terminated.
        unsafe {
            let mut payload: crate::abi::z_owned_bytes_t = std::mem::zeroed();
            assert_eq!(
                crate::bytes::z_bytes_copy_from_str(&mut payload, text.as_ptr()),
                Z_OK
            );
            payload
        }
    }

    /// Send by `send` until `heard` counts a sample, within a bound that only names a stall:
    /// the subscriber's declaration reaches the sender's session after the declaring call
    /// returns, and a sample sent before it arrives is routed to no one.
    fn send_until_heard(heard: &Heard, mut send: impl FnMut() -> ZResult) -> bool {
        let stall = std::time::Instant::now() + std::time::Duration::from_secs(20);
        while std::time::Instant::now() < stall {
            assert_eq!(send(), Z_OK);
            if heard.samples.load(std::sync::atomic::Ordering::SeqCst) > 0 {
                return true;
            }
            std::thread::sleep(std::time::Duration::from_millis(20));
        }
        false
    }

    /// Two sessions of the cooperative engine, a peer that listens and a client that dials it,
    /// carry a publication each way through the doors: the client's `z_put` reaches the peer's
    /// subscriber, and the peer's declared publisher reaches the client's, each with its payload
    /// whole. The engine on both ends is this one; the same doors against a different
    /// implementation are the zenohd lane's. Turned red by a door that publishes or subscribes
    /// beside the port (a put that reaches no face, a subscriber whose declaration is not sent).
    #[test]
    fn a_publication_crosses_two_sessions_of_the_engine_each_way() {
        use crate::abi::{
            z_moved_bytes_t, z_moved_publisher_t, z_moved_session_t, z_moved_subscriber_t,
            z_owned_publisher_t, z_view_keyexpr_t,
        };
        use crate::keyexpr::{z_view_keyexpr_from_str, z_view_keyexpr_loan};

        let endpoint = format!(
            "[\"tcp/127.0.0.1:{}\"]",
            wz_runtime_tokio_test_support::free_port()
        );
        let to_peer: &'static Heard = Box::leak(Box::default());
        let to_client: &'static Heard = Box::leak(Box::default());
        // SAFETY: every handle is a local of the test's, used on this thread and dropped by move.
        unsafe {
            let (code, mut peer) = open_stating(&[
                ("mode", "\"peer\"".to_owned()),
                ("listen/endpoints", endpoint.clone()),
            ]);
            assert_eq!(code, Z_OK, "the peer listens");
            let (code, mut client) = open_stating(&[
                ("mode", "\"client\"".to_owned()),
                ("connect/endpoints", endpoint),
            ]);
            assert_eq!(code, Z_OK, "the client reaches the peer");

            let key = CString::new("wz/coop/crossing").unwrap();
            let mut view: z_view_keyexpr_t = std::mem::zeroed();
            assert_eq!(z_view_keyexpr_from_str(&mut view, key.as_ptr()), Z_OK);
            let ke = z_view_keyexpr_loan(&view);

            let mut at_peer = subscribe(&peer, ke, to_peer);
            assert!(
                send_until_heard(to_peer, || {
                    let mut payload = payload_of(5);
                    crate::put::z_put(
                        z_session_loan(&client),
                        ke,
                        (&mut payload as *mut crate::abi::z_owned_bytes_t)
                            .cast::<z_moved_bytes_t>(),
                        std::ptr::null_mut(),
                    )
                }),
                "the client's put reached the peer's subscriber"
            );
            assert_eq!(to_peer.bytes.load(std::sync::atomic::Ordering::SeqCst), 5);

            let mut at_client = subscribe(&client, ke, to_client);
            let mut publisher: z_owned_publisher_t = std::mem::zeroed();
            assert_eq!(
                crate::publisher::z_declare_publisher(
                    z_session_loan(&peer),
                    &mut publisher,
                    ke,
                    std::ptr::null_mut()
                ),
                Z_OK
            );
            assert!(
                send_until_heard(to_client, || {
                    let mut payload = payload_of(9);
                    crate::publisher::z_publisher_put(
                        crate::publisher::z_publisher_loan(&publisher),
                        (&mut payload as *mut crate::abi::z_owned_bytes_t)
                            .cast::<z_moved_bytes_t>(),
                        std::ptr::null_mut(),
                    )
                }),
                "the peer's publisher reached the client's subscriber"
            );
            assert_eq!(to_client.bytes.load(std::sync::atomic::Ordering::SeqCst), 9);

            assert_eq!(
                crate::publisher::z_undeclare_publisher(
                    (&mut publisher as *mut z_owned_publisher_t).cast::<z_moved_publisher_t>()
                ),
                Z_OK
            );
            for subscriber in [&mut at_client, &mut at_peer] {
                assert_eq!(
                    crate::sub::z_undeclare_subscriber(
                        (subscriber as *mut crate::abi::z_owned_subscriber_t)
                            .cast::<z_moved_subscriber_t>()
                    ),
                    Z_OK
                );
            }
            z_session_drop((&mut client as *mut z_owned_session_t).cast::<z_moved_session_t>());
            z_session_drop((&mut peer as *mut z_owned_session_t).cast::<z_moved_session_t>());
        }
    }

    /// A client of the cooperative engine dials a `udp/` endpoint where the build dials them
    /// (`link-udp`), and a put it makes over that link reaches the subscriber of the peer that
    /// listens there whole. Turned red by host links without their datagram links, which refuse
    /// the endpoint by its scheme.
    #[cfg(feature = "link-udp")]
    #[test]
    fn a_client_reaches_a_peer_over_udp() {
        use crate::abi::{
            z_moved_bytes_t, z_moved_session_t, z_moved_subscriber_t, z_view_keyexpr_t,
        };
        use crate::keyexpr::{z_view_keyexpr_from_str, z_view_keyexpr_loan};

        let endpoint = format!(
            "[\"udp/127.0.0.1:{}\"]",
            wz_runtime_tokio_test_support::free_port()
        );
        let heard: &'static Heard = Box::leak(Box::default());
        // SAFETY: every handle is a local of the test's, used on this thread and dropped by move.
        unsafe {
            let (code, mut peer) = open_stating(&[
                ("mode", "\"peer\"".to_owned()),
                ("listen/endpoints", endpoint.clone()),
            ]);
            assert_eq!(code, Z_OK, "the peer listens on udp/");
            let (code, mut client) = open_stating(&[
                ("mode", "\"client\"".to_owned()),
                ("connect/endpoints", endpoint),
            ]);
            assert_eq!(code, Z_OK, "the client reaches the peer over udp/");

            let key = CString::new("wz/coop/udp").unwrap();
            let mut view: z_view_keyexpr_t = std::mem::zeroed();
            assert_eq!(z_view_keyexpr_from_str(&mut view, key.as_ptr()), Z_OK);
            let ke = z_view_keyexpr_loan(&view);
            let mut at_peer = subscribe(&peer, ke, heard);
            assert!(
                send_until_heard(heard, || {
                    let mut payload = payload_of(7);
                    crate::put::z_put(
                        z_session_loan(&client),
                        ke,
                        (&mut payload as *mut crate::abi::z_owned_bytes_t)
                            .cast::<z_moved_bytes_t>(),
                        std::ptr::null_mut(),
                    )
                }),
                "the client's put reached the peer's subscriber"
            );
            assert_eq!(heard.bytes.load(std::sync::atomic::Ordering::SeqCst), 7);
            assert_eq!(
                crate::sub::z_undeclare_subscriber(
                    (&mut at_peer as *mut crate::abi::z_owned_subscriber_t)
                        .cast::<z_moved_subscriber_t>()
                ),
                Z_OK
            );
            z_session_drop((&mut client as *mut z_owned_session_t).cast::<z_moved_session_t>());
            z_session_drop((&mut peer as *mut z_owned_session_t).cast::<z_moved_session_t>());
        }
    }

    /// A build that dials no `udp/` (`link-udp` off) refuses a client's `udp/` endpoint at its
    /// open, as a scheme its links do not carry. The CONTROL is the build with it, which reaches a
    /// peer there (`a_client_reaches_a_peer_over_udp`).
    #[cfg(not(feature = "link-udp"))]
    #[test]
    fn a_build_without_udp_refuses_a_udp_endpoint() {
        let endpoint = format!(
            "[\"udp/127.0.0.1:{}\"]",
            wz_runtime_tokio_test_support::free_port()
        );
        // SAFETY: the session is a local of the test's, dropped by move.
        unsafe {
            let (code, mut client) = open_stating(&[
                ("mode", "\"client\"".to_owned()),
                ("connect/endpoints", endpoint),
            ]);
            assert_ne!(code, Z_OK, "the udp/ endpoint is refused");
            z_session_drop(
                (&mut client as *mut z_owned_session_t).cast::<crate::abi::z_moved_session_t>(),
            );
        }
    }

    #[cfg(feature = "queryable")]
    unsafe extern "C" fn no_query(
        _query: *mut crate::abi::z_loaned_query_t,
        _context: *mut std::ffi::c_void,
    ) {
    }

    /// A query closure of `no_query` whose `drop` counts into `dropped`.
    #[cfg(feature = "queryable")]
    fn query_closure(
        dropped: &std::sync::atomic::AtomicUsize,
    ) -> crate::abi::z_owned_closure_query_t {
        // SAFETY: the closure is a local handed on by move; the context outlives the test.
        unsafe {
            let mut closure: crate::abi::z_owned_closure_query_t = std::mem::zeroed();
            crate::query::z_closure_query(
                &mut closure,
                Some(no_query),
                Some(count_drop),
                (dropped as *const std::sync::atomic::AtomicUsize)
                    .cast_mut()
                    .cast(),
            );
            closure
        }
    }

    /// The queryable doors answer a session that is not there with `Z_ENULL`, the owned and the
    /// background form alike, each letting go of the closure it was moved once and leaving the
    /// queryable in its gravestone state. Turned red by a door the cooperative build does not
    /// hold, one that reads the slot of a session that is not there, or one that keeps a moved
    /// closure.
    #[cfg(feature = "queryable")]
    #[test]
    fn the_queryable_doors_answer_a_session_that_is_not_there() {
        use crate::abi::{z_moved_closure_query_t, z_owned_queryable_t, z_view_keyexpr_t};
        use crate::keyexpr::{z_view_keyexpr_from_str, z_view_keyexpr_loan};
        use crate::query::{
            z_declare_background_queryable, z_declare_queryable, z_internal_queryable_check,
        };

        let dropped = std::sync::atomic::AtomicUsize::new(0);
        // SAFETY: the pointers are null or locals of the test's, live for every call.
        unsafe {
            let session: z_owned_session_t = std::mem::zeroed();
            let loaned = z_session_loan(&session);
            let key = CString::new("wz/coop/queryable").unwrap();
            let mut view: z_view_keyexpr_t = std::mem::zeroed();
            assert_eq!(z_view_keyexpr_from_str(&mut view, key.as_ptr()), Z_OK);
            let ke = z_view_keyexpr_loan(&view);

            let mut closure = query_closure(&dropped);
            let mut queryable: z_owned_queryable_t = std::mem::zeroed();
            assert_eq!(
                z_declare_queryable(
                    loaned,
                    &mut queryable,
                    ke,
                    (&mut closure as *mut crate::abi::z_owned_closure_query_t)
                        .cast::<z_moved_closure_query_t>(),
                    std::ptr::null_mut(),
                ),
                Z_ENULL
            );
            assert!(!z_internal_queryable_check(&queryable), "a gravestone");

            let mut closure = query_closure(&dropped);
            assert_eq!(
                z_declare_background_queryable(
                    loaned,
                    ke,
                    (&mut closure as *mut crate::abi::z_owned_closure_query_t)
                        .cast::<z_moved_closure_query_t>(),
                    std::ptr::null_mut(),
                ),
                Z_ENULL
            );
            assert_eq!(
                dropped.load(std::sync::atomic::Ordering::SeqCst),
                2,
                "each closure was let go of once"
            );
        }
    }

    /// A queryable is declared on a session of the cooperative engine through the port: the
    /// declaration answers `Z_OK` with a queryable that names its key, and its undeclaration
    /// `Z_OK` with the handle left in its gravestone state. Turned red by a declaration that
    /// does not reach the engine's rows (a refusal) or a queryable that keeps no key.
    #[cfg(feature = "queryable")]
    #[test]
    fn a_queryable_is_declared_and_undeclared_on_a_session_of_the_engine() {
        use crate::abi::{
            z_moved_closure_query_t, z_moved_queryable_t, z_moved_session_t, z_owned_queryable_t,
            z_view_keyexpr_t,
        };
        use crate::keyexpr::{keyexpr_str, z_view_keyexpr_from_str, z_view_keyexpr_loan};
        use crate::query::{
            z_declare_queryable, z_internal_queryable_check, z_queryable_keyexpr, z_queryable_loan,
            z_undeclare_queryable,
        };

        let endpoint = format!(
            "[\"tcp/127.0.0.1:{}\"]",
            wz_runtime_tokio_test_support::free_port()
        );
        let dropped: &'static std::sync::atomic::AtomicUsize = Box::leak(Box::default());
        // SAFETY: every handle is a local of the test's, used on this thread and dropped by move.
        unsafe {
            let (code, mut peer) = open_stating(&[
                ("mode", "\"peer\"".to_owned()),
                ("listen/endpoints", endpoint),
            ]);
            assert_eq!(code, Z_OK, "the peer listens");
            let key = CString::new("wz/coop/answers").unwrap();
            let mut view: z_view_keyexpr_t = std::mem::zeroed();
            assert_eq!(z_view_keyexpr_from_str(&mut view, key.as_ptr()), Z_OK);

            let mut closure = query_closure(dropped);
            let mut queryable: z_owned_queryable_t = std::mem::zeroed();
            assert_eq!(
                z_declare_queryable(
                    z_session_loan(&peer),
                    &mut queryable,
                    z_view_keyexpr_loan(&view),
                    (&mut closure as *mut crate::abi::z_owned_closure_query_t)
                        .cast::<z_moved_closure_query_t>(),
                    std::ptr::null_mut(),
                ),
                Z_OK
            );
            assert!(z_internal_queryable_check(&queryable));
            assert_eq!(
                keyexpr_str(z_queryable_keyexpr(z_queryable_loan(&queryable))),
                Some("wz/coop/answers")
            );
            assert_eq!(
                z_undeclare_queryable(
                    (&mut queryable as *mut z_owned_queryable_t).cast::<z_moved_queryable_t>()
                ),
                Z_OK
            );
            assert!(!z_internal_queryable_check(&queryable), "a gravestone");
            z_session_drop((&mut peer as *mut z_owned_session_t).cast::<z_moved_session_t>());
        }
    }

    /// What a get's reply closure was handed: how many replies were ok, the bytes the last one
    /// carried, and how many of its gets ended (its `drop`).
    #[cfg(feature = "query")]
    #[derive(Default)]
    struct Answered {
        replies: std::sync::atomic::AtomicUsize,
        bytes: std::sync::atomic::AtomicUsize,
        ended: std::sync::atomic::AtomicUsize,
    }

    #[cfg(feature = "query")]
    unsafe extern "C" fn take_reply(
        reply: *mut crate::abi::z_loaned_reply_t,
        context: *mut std::ffi::c_void,
    ) {
        // SAFETY: the context is a leaked `Answered` of the test's; the reply is the door's, live
        // for this call.
        unsafe {
            let answered = &*(context as *const Answered);
            if crate::get::z_reply_is_ok(reply) {
                let sample = crate::get::z_reply_ok(reply);
                let len = crate::bytes::z_bytes_len(crate::sample::z_sample_payload(sample));
                answered
                    .bytes
                    .store(len, std::sync::atomic::Ordering::SeqCst);
                answered
                    .replies
                    .fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            }
        }
    }

    #[cfg(feature = "query")]
    unsafe extern "C" fn end_get(context: *mut std::ffi::c_void) {
        // SAFETY: the context is a leaked `Answered` of the test's.
        unsafe { &*(context as *const Answered) }
            .ended
            .fetch_add(1, std::sync::atomic::Ordering::SeqCst);
    }

    /// A reply closure whose replies and end `answered` counts.
    #[cfg(feature = "query")]
    fn reply_closure(answered: &Answered) -> crate::abi::z_owned_closure_reply_t {
        // SAFETY: the closure is a local handed on by move; the context outlives every call.
        unsafe {
            let mut closure: crate::abi::z_owned_closure_reply_t = std::mem::zeroed();
            crate::get::z_closure_reply(
                &mut closure,
                Some(take_reply),
                Some(end_get),
                (answered as *const Answered).cast_mut().cast(),
            );
            closure
        }
    }

    /// The get doors answer a session that is not there as zenoh-c does: `z_get` with `Z_ENULL`,
    /// its closure let go of once, and `z_declare_querier` with `Z_ENULL` and the querier left in
    /// its gravestone state. Turned red by a door the cooperative build does not hold, one that
    /// reads the slot of a session that is not there, or one that keeps the closure it was moved.
    #[cfg(feature = "query")]
    #[test]
    fn the_get_doors_answer_a_session_that_is_not_there() {
        use crate::abi::{z_moved_closure_reply_t, z_owned_querier_t, z_view_keyexpr_t};
        use crate::keyexpr::{z_view_keyexpr_from_str, z_view_keyexpr_loan};
        use crate::querier::{z_declare_querier, z_internal_querier_check};

        let answered = Answered::default();
        // SAFETY: the pointers are null or locals of the test's, live for every call.
        unsafe {
            let session: z_owned_session_t = std::mem::zeroed();
            let loaned = z_session_loan(&session);
            let key = CString::new("wz/coop/asking").unwrap();
            let mut view: z_view_keyexpr_t = std::mem::zeroed();
            assert_eq!(z_view_keyexpr_from_str(&mut view, key.as_ptr()), Z_OK);
            let ke = z_view_keyexpr_loan(&view);

            let mut closure = reply_closure(&answered);
            assert_eq!(
                crate::get::z_get(
                    loaned,
                    ke,
                    std::ptr::null(),
                    (&mut closure as *mut crate::abi::z_owned_closure_reply_t)
                        .cast::<z_moved_closure_reply_t>(),
                    std::ptr::null_mut(),
                ),
                Z_ENULL
            );
            assert_eq!(
                answered.ended.load(std::sync::atomic::Ordering::SeqCst),
                1,
                "the get's closure was let go of once"
            );
            assert_eq!(
                answered.replies.load(std::sync::atomic::Ordering::SeqCst),
                0
            );

            let mut querier: z_owned_querier_t = std::mem::zeroed();
            assert_eq!(
                z_declare_querier(loaned, &mut querier, ke, std::ptr::null_mut()),
                Z_ENULL
            );
            assert!(!z_internal_querier_check(&querier), "a gravestone");
        }
    }

    /// A queryable's call that answers each query on the query's key with a payload of
    /// `*context` bytes.
    #[cfg(all(feature = "query", feature = "queryable"))]
    unsafe extern "C" fn answer_with(
        query: *mut crate::abi::z_loaned_query_t,
        context: *mut std::ffi::c_void,
    ) {
        // SAFETY: the context is a `'static usize` of the test's; the query is the door's, live
        // for this call.
        unsafe {
            let mut payload = payload_of(*(context as *const usize));
            // A reply refused is no reply, which the asking side's count reads.
            let _ = crate::query::z_query_reply(
                query,
                crate::query::z_query_keyexpr(query),
                (&mut payload as *mut crate::abi::z_owned_bytes_t)
                    .cast::<crate::abi::z_moved_bytes_t>(),
                std::ptr::null_mut(),
            );
        }
    }

    /// A queryable of `key` on `session` that answers each query with `len` bytes.
    #[cfg(all(feature = "query", feature = "queryable"))]
    unsafe fn answer_on(
        session: &z_owned_session_t,
        key: *const crate::abi::z_loaned_keyexpr_t,
        len: &'static usize,
    ) -> crate::abi::z_owned_queryable_t {
        use crate::abi::{z_moved_closure_query_t, z_owned_closure_query_t};
        // SAFETY: the closure and the queryable are locals handed on; the context is 'static.
        unsafe {
            let mut closure: z_owned_closure_query_t = std::mem::zeroed();
            crate::query::z_closure_query(
                &mut closure,
                Some(answer_with),
                None,
                (len as *const usize).cast_mut().cast(),
            );
            let mut queryable: crate::abi::z_owned_queryable_t = std::mem::zeroed();
            assert_eq!(
                crate::query::z_declare_queryable(
                    z_session_loan(session),
                    &mut queryable,
                    key,
                    (&mut closure as *mut z_owned_closure_query_t)
                        .cast::<z_moved_closure_query_t>(),
                    std::ptr::null_mut(),
                ),
                Z_OK
            );
            queryable
        }
    }

    /// The bound of each get of the round trips, short so that one asked before what answers it
    /// arrived ends soon.
    #[cfg(any(
        all(feature = "query", feature = "queryable"),
        feature = "liveliness-get"
    ))]
    const GET_TIMEOUT_MS: u64 = 1000;

    /// Ask by `ask`, each get waited for to its end, until `answered` counts a reply, within a
    /// bound that only names a stall: a queryable's declaration reaches the asking session after
    /// the declaring call returns, and a get asked before it may be answered by no one.
    #[cfg(all(feature = "query", feature = "queryable"))]
    fn ask_until_answered(answered: &Answered, mut ask: impl FnMut() -> ZResult) -> bool {
        use std::sync::atomic::Ordering::SeqCst;
        let stall = std::time::Instant::now() + std::time::Duration::from_secs(20);
        while std::time::Instant::now() < stall {
            let ended = answered.ended.load(SeqCst);
            assert_eq!(ask(), Z_OK);
            while answered.ended.load(SeqCst) == ended && std::time::Instant::now() < stall {
                std::thread::sleep(std::time::Duration::from_millis(10));
            }
            if answered.replies.load(SeqCst) > 0 {
                return true;
            }
        }
        false
    }

    /// Two sessions of the cooperative engine, a peer that listens and a client that dials it,
    /// carry a query each way through the doors: the client's `z_get` reaches the peer's
    /// queryable, and a querier the peer declares reaches the client's, each answered with its
    /// payload whole and each get ended by its closure's `drop`. Each way asks its own key, so a
    /// session's own queryable answers none of its gets. Turned red by a door that asks or answers
    /// beside the port (a get that reaches no face, a reply that is not sent back).
    #[cfg(all(feature = "query", feature = "queryable"))]
    #[test]
    fn a_query_crosses_two_sessions_of_the_engine_each_way() {
        use crate::abi::{
            z_moved_closure_reply_t, z_moved_querier_t, z_moved_queryable_t, z_moved_session_t,
            z_owned_closure_reply_t, z_owned_querier_t, z_owned_queryable_t, z_view_keyexpr_t,
        };
        use crate::keyexpr::{z_view_keyexpr_from_str, z_view_keyexpr_loan};
        use crate::querier::{
            z_declare_querier, z_querier_get, z_querier_loan, z_querier_options_default,
            z_querier_options_t, z_undeclare_querier,
        };
        use std::sync::atomic::Ordering::SeqCst;

        static PEER_ANSWERS: usize = 6;
        static CLIENT_ANSWERS: usize = 11;
        let endpoint = format!(
            "[\"tcp/127.0.0.1:{}\"]",
            wz_runtime_tokio_test_support::free_port()
        );
        let to_client: &'static Answered = Box::leak(Box::default());
        let to_peer: &'static Answered = Box::leak(Box::default());
        // SAFETY: every handle is a local of the test's, used on this thread and dropped by move.
        unsafe {
            let (code, mut peer) = open_stating(&[
                ("mode", "\"peer\"".to_owned()),
                ("listen/endpoints", endpoint.clone()),
            ]);
            assert_eq!(code, Z_OK, "the peer listens");
            let (code, mut client) = open_stating(&[
                ("mode", "\"client\"".to_owned()),
                ("connect/endpoints", endpoint),
            ]);
            assert_eq!(code, Z_OK, "the client reaches the peer");

            let peer_key = CString::new("wz/coop/asking/peer").unwrap();
            let mut peer_view: z_view_keyexpr_t = std::mem::zeroed();
            assert_eq!(
                z_view_keyexpr_from_str(&mut peer_view, peer_key.as_ptr()),
                Z_OK
            );
            let client_key = CString::new("wz/coop/asking/client").unwrap();
            let mut client_view: z_view_keyexpr_t = std::mem::zeroed();
            assert_eq!(
                z_view_keyexpr_from_str(&mut client_view, client_key.as_ptr()),
                Z_OK
            );

            let mut at_peer = answer_on(&peer, z_view_keyexpr_loan(&peer_view), &PEER_ANSWERS);
            assert!(
                ask_until_answered(to_client, || {
                    let mut closure = reply_closure(to_client);
                    let mut options: crate::get::z_get_options_t = std::mem::zeroed();
                    crate::get::z_get_options_default(&mut options);
                    options.timeout_ms = GET_TIMEOUT_MS;
                    crate::get::z_get(
                        z_session_loan(&client),
                        z_view_keyexpr_loan(&peer_view),
                        std::ptr::null(),
                        (&mut closure as *mut z_owned_closure_reply_t)
                            .cast::<z_moved_closure_reply_t>(),
                        &mut options,
                    )
                }),
                "the client's get reached the peer's queryable"
            );
            assert_eq!(to_client.bytes.load(SeqCst), PEER_ANSWERS);

            let mut at_client =
                answer_on(&client, z_view_keyexpr_loan(&client_view), &CLIENT_ANSWERS);
            let mut options: z_querier_options_t = std::mem::zeroed();
            z_querier_options_default(&mut options);
            options.timeout_ms = GET_TIMEOUT_MS;
            let mut querier: z_owned_querier_t = std::mem::zeroed();
            assert_eq!(
                z_declare_querier(
                    z_session_loan(&peer),
                    &mut querier,
                    z_view_keyexpr_loan(&client_view),
                    &mut options,
                ),
                Z_OK
            );
            assert!(
                ask_until_answered(to_peer, || {
                    let mut closure = reply_closure(to_peer);
                    z_querier_get(
                        z_querier_loan(&querier),
                        std::ptr::null(),
                        (&mut closure as *mut z_owned_closure_reply_t)
                            .cast::<z_moved_closure_reply_t>(),
                        std::ptr::null_mut(),
                    )
                }),
                "the peer's querier reached the client's queryable"
            );
            assert_eq!(to_peer.bytes.load(SeqCst), CLIENT_ANSWERS);

            assert_eq!(
                z_undeclare_querier(
                    (&mut querier as *mut z_owned_querier_t).cast::<z_moved_querier_t>()
                ),
                Z_OK
            );
            for queryable in [&mut at_client, &mut at_peer] {
                assert_eq!(
                    crate::query::z_undeclare_queryable(
                        (queryable as *mut z_owned_queryable_t).cast::<z_moved_queryable_t>()
                    ),
                    Z_OK
                );
            }
            z_session_drop((&mut client as *mut z_owned_session_t).cast::<z_moved_session_t>());
            z_session_drop((&mut peer as *mut z_owned_session_t).cast::<z_moved_session_t>());
        }
    }

    /// A key declared on the client is published by its id and reaches the peer's subscriber,
    /// and its undeclaration answers as zenoh-c's: `Z_OK` on the session that declared it and on
    /// a key that holds no declaration, `Z_EGENERIC` on another session, `Z_ENULL` with no key or
    /// no session, the moved key gravestoned on every path. Turned red by a declaration that binds
    /// no id, an alias the peer cannot read, or a hold given back to an engine that never took it.
    #[test]
    fn a_declared_key_is_published_by_its_id_and_undeclared_on_its_own_session() {
        use crate::abi::{
            z_moved_bytes_t, z_moved_keyexpr_t, z_moved_session_t, z_moved_subscriber_t,
            z_owned_keyexpr_t, z_view_keyexpr_t,
        };
        use crate::keyexpr::{
            keyexpr_mapping, z_declare_keyexpr, z_internal_keyexpr_check, z_keyexpr_from_str,
            z_keyexpr_loan, z_undeclare_keyexpr, z_view_keyexpr_from_str, z_view_keyexpr_loan,
        };

        let moved = |key: &mut z_owned_keyexpr_t| {
            (key as *mut z_owned_keyexpr_t).cast::<z_moved_keyexpr_t>()
        };
        let endpoint = format!(
            "[\"tcp/127.0.0.1:{}\"]",
            wz_runtime_tokio_test_support::free_port()
        );
        let heard: &'static Heard = Box::leak(Box::default());
        // SAFETY: every handle is a local of the test's, used on this thread and dropped by move.
        unsafe {
            let (code, mut peer) = open_stating(&[
                ("mode", "\"peer\"".to_owned()),
                ("listen/endpoints", endpoint.clone()),
            ]);
            assert_eq!(code, Z_OK, "the peer listens");
            let (code, mut client) = open_stating(&[
                ("mode", "\"client\"".to_owned()),
                ("connect/endpoints", endpoint),
            ]);
            assert_eq!(code, Z_OK, "the client reaches the peer");

            let text = CString::new("wz/coop/declared").unwrap();
            let mut view: z_view_keyexpr_t = std::mem::zeroed();
            assert_eq!(z_view_keyexpr_from_str(&mut view, text.as_ptr()), Z_OK);
            let mut subscriber = subscribe(&peer, z_view_keyexpr_loan(&view), heard);

            let mut declared: z_owned_keyexpr_t = std::mem::zeroed();
            assert_eq!(
                z_declare_keyexpr(
                    z_session_loan(&client),
                    &mut declared,
                    z_view_keyexpr_loan(&view)
                ),
                Z_OK
            );
            assert!(
                keyexpr_mapping(z_keyexpr_loan(&declared)).is_some(),
                "the declaration binds an id"
            );
            assert!(
                send_until_heard(heard, || {
                    let mut payload = payload_of(7);
                    crate::put::z_put(
                        z_session_loan(&client),
                        z_keyexpr_loan(&declared),
                        (&mut payload as *mut crate::abi::z_owned_bytes_t)
                            .cast::<z_moved_bytes_t>(),
                        std::ptr::null_mut(),
                    )
                }),
                "a put by the declared key reached the peer's subscriber"
            );
            assert_eq!(heard.bytes.load(std::sync::atomic::Ordering::SeqCst), 7);

            let mut elsewhere: z_owned_keyexpr_t = std::mem::zeroed();
            assert_eq!(
                z_declare_keyexpr(
                    z_session_loan(&client),
                    &mut elsewhere,
                    z_view_keyexpr_loan(&view)
                ),
                Z_OK
            );
            assert_eq!(
                z_undeclare_keyexpr(z_session_loan(&peer), moved(&mut elsewhere)),
                crate::result::Z_EGENERIC,
                "a key another session declared"
            );
            assert!(!z_internal_keyexpr_check(&elsewhere), "a gravestone");
            assert_eq!(
                z_undeclare_keyexpr(z_session_loan(&client), moved(&mut declared)),
                Z_OK
            );
            assert!(!z_internal_keyexpr_check(&declared), "a gravestone");

            let mut plain: z_owned_keyexpr_t = std::mem::zeroed();
            assert_eq!(z_keyexpr_from_str(&mut plain, text.as_ptr()), Z_OK);
            assert_eq!(
                z_undeclare_keyexpr(z_session_loan(&client), moved(&mut plain)),
                Z_OK
            );
            assert_eq!(
                z_undeclare_keyexpr(z_session_loan(&client), std::ptr::null_mut()),
                Z_ENULL
            );

            let missing: z_owned_session_t = std::mem::zeroed();
            let mut refused: z_owned_keyexpr_t = std::mem::zeroed();
            assert_eq!(
                z_declare_keyexpr(
                    z_session_loan(&missing),
                    &mut refused,
                    z_view_keyexpr_loan(&view)
                ),
                Z_ENULL
            );
            assert!(!z_internal_keyexpr_check(&refused), "a gravestone");

            assert_eq!(
                crate::sub::z_undeclare_subscriber(
                    (&mut subscriber as *mut crate::abi::z_owned_subscriber_t)
                        .cast::<z_moved_subscriber_t>()
                ),
                Z_OK
            );
            z_session_drop((&mut client as *mut z_owned_session_t).cast::<z_moved_session_t>());
            z_session_drop((&mut peer as *mut z_owned_session_t).cast::<z_moved_session_t>());
        }
    }

    /// What a liveliness subscriber was told: how many tokens appeared and how many went away.
    #[cfg(feature = "liveliness")]
    #[derive(Default)]
    struct Tokens {
        alive: std::sync::atomic::AtomicUsize,
        gone: std::sync::atomic::AtomicUsize,
    }

    #[cfg(feature = "liveliness")]
    unsafe extern "C" fn count_tokens(
        sample: *const crate::abi::z_loaned_sample_t,
        context: *mut std::ffi::c_void,
    ) {
        use std::sync::atomic::Ordering::SeqCst;
        // SAFETY: the context is a leaked `Tokens` of the test's; the sample is live for the call.
        unsafe {
            let tokens = &*(context as *const Tokens);
            match crate::sample::z_sample_kind(sample) {
                crate::abi::Z_SAMPLE_KIND_PUT => tokens.alive.fetch_add(1, SeqCst),
                crate::abi::Z_SAMPLE_KIND_DELETE => tokens.gone.fetch_add(1, SeqCst),
                _ => 0,
            };
        }
    }

    /// Whether `check` holds within a bound that only names a stall: a declaration reaches the
    /// other session after the declaring call returns.
    #[cfg(feature = "liveliness")]
    fn within_stall(check: impl Fn() -> bool) -> bool {
        let stall = std::time::Instant::now() + std::time::Duration::from_secs(20);
        while std::time::Instant::now() < stall {
            if check() {
                return true;
            }
            std::thread::sleep(std::time::Duration::from_millis(20));
        }
        check()
    }

    /// A token the peer declares is told to the client's liveliness subscriber as a PUT, and its
    /// retraction as a DELETE, whether the program undeclares the token or drops it; the doors
    /// answer a session that is not there with `Z_ENULL`, the token left in its gravestone state
    /// and the subscriber's closure let go of once. The subscriber asks for the tokens that stand
    /// as well (`history`), so a token declared before its question arrives is told too. Turned
    /// red by a token or a subscription declared beside the port, or a token whose undeclaration
    /// or drop does not retract it.
    #[cfg(feature = "liveliness")]
    #[test]
    fn a_peers_token_is_told_to_a_clients_liveliness_subscriber_until_it_goes() {
        use std::sync::atomic::Ordering::SeqCst;

        use crate::abi::{
            z_moved_closure_sample_t, z_moved_liveliness_token_t, z_moved_session_t,
            z_moved_subscriber_t, z_owned_closure_sample_t, z_owned_liveliness_token_t,
            z_owned_subscriber_t, z_view_keyexpr_t,
        };
        use crate::keyexpr::{z_view_keyexpr_from_str, z_view_keyexpr_loan};
        use crate::liveliness::{
            z_internal_liveliness_token_check, z_liveliness_declare_subscriber,
            z_liveliness_declare_token, z_liveliness_subscriber_options_t, z_liveliness_token_drop,
            z_liveliness_undeclare_token,
        };

        let endpoint = format!(
            "[\"tcp/127.0.0.1:{}\"]",
            wz_runtime_tokio_test_support::free_port()
        );
        let tokens: &'static Tokens = Box::leak(Box::default());
        let dropped = std::sync::atomic::AtomicUsize::new(0);
        // SAFETY: every handle is a local of the test's, used on this thread and dropped by move;
        // the subscriber's context is 'static.
        unsafe {
            let (code, mut peer) = open_stating(&[
                ("mode", "\"peer\"".to_owned()),
                ("listen/endpoints", endpoint.clone()),
            ]);
            assert_eq!(code, Z_OK, "the peer listens");
            let (code, mut client) = open_stating(&[
                ("mode", "\"client\"".to_owned()),
                ("connect/endpoints", endpoint),
            ]);
            assert_eq!(code, Z_OK, "the client reaches the peer");

            let text = CString::new("wz/coop/alive").unwrap();
            let mut view: z_view_keyexpr_t = std::mem::zeroed();
            assert_eq!(z_view_keyexpr_from_str(&mut view, text.as_ptr()), Z_OK);
            let ke = z_view_keyexpr_loan(&view);

            let mut closure: z_owned_closure_sample_t = std::mem::zeroed();
            crate::sub::z_closure_sample(
                &mut closure,
                Some(count_tokens),
                None,
                (tokens as *const Tokens).cast_mut().cast(),
            );
            let mut options = z_liveliness_subscriber_options_t { history: true };
            let mut subscriber: z_owned_subscriber_t = std::mem::zeroed();
            assert_eq!(
                z_liveliness_declare_subscriber(
                    z_session_loan(&client),
                    &mut subscriber,
                    ke,
                    (&mut closure as *mut z_owned_closure_sample_t)
                        .cast::<z_moved_closure_sample_t>(),
                    &mut options,
                ),
                Z_OK
            );

            let mut token: z_owned_liveliness_token_t = std::mem::zeroed();
            assert_eq!(
                z_liveliness_declare_token(z_session_loan(&peer), &mut token, ke, std::ptr::null()),
                Z_OK
            );
            assert!(
                within_stall(|| tokens.alive.load(SeqCst) == 1),
                "the token was told to the client"
            );
            assert_eq!(
                tokens.gone.load(SeqCst),
                0,
                "no retraction while the token stands"
            );
            assert_eq!(
                z_liveliness_undeclare_token(
                    (&mut token as *mut z_owned_liveliness_token_t)
                        .cast::<z_moved_liveliness_token_t>()
                ),
                Z_OK
            );
            assert!(!z_internal_liveliness_token_check(&token), "a gravestone");
            assert!(
                within_stall(|| tokens.gone.load(SeqCst) == 1),
                "the undeclaration was told to the client"
            );

            let mut dropped_token: z_owned_liveliness_token_t = std::mem::zeroed();
            assert_eq!(
                z_liveliness_declare_token(
                    z_session_loan(&peer),
                    &mut dropped_token,
                    ke,
                    std::ptr::null()
                ),
                Z_OK
            );
            assert!(
                within_stall(|| tokens.alive.load(SeqCst) == 2),
                "the second token"
            );
            z_liveliness_token_drop(
                (&mut dropped_token as *mut z_owned_liveliness_token_t)
                    .cast::<z_moved_liveliness_token_t>(),
            );
            assert!(
                within_stall(|| tokens.gone.load(SeqCst) == 2),
                "the drop retracted the token"
            );

            let missing: z_owned_session_t = std::mem::zeroed();
            let mut refused: z_owned_liveliness_token_t = std::mem::zeroed();
            assert_eq!(
                z_liveliness_declare_token(
                    z_session_loan(&missing),
                    &mut refused,
                    ke,
                    std::ptr::null()
                ),
                Z_ENULL
            );
            assert!(!z_internal_liveliness_token_check(&refused), "a gravestone");
            let mut refused_closure: z_owned_closure_sample_t = std::mem::zeroed();
            crate::sub::z_closure_sample(
                &mut refused_closure,
                Some(count_tokens),
                Some(count_drop),
                (&dropped as *const std::sync::atomic::AtomicUsize)
                    .cast_mut()
                    .cast(),
            );
            let mut refused_subscriber: z_owned_subscriber_t = std::mem::zeroed();
            assert_eq!(
                z_liveliness_declare_subscriber(
                    z_session_loan(&missing),
                    &mut refused_subscriber,
                    ke,
                    (&mut refused_closure as *mut z_owned_closure_sample_t)
                        .cast::<z_moved_closure_sample_t>(),
                    std::ptr::null_mut(),
                ),
                Z_ENULL
            );
            assert_eq!(
                dropped.load(SeqCst),
                1,
                "the refused closure was let go of once"
            );

            assert_eq!(
                crate::sub::z_undeclare_subscriber(
                    (&mut subscriber as *mut z_owned_subscriber_t).cast::<z_moved_subscriber_t>()
                ),
                Z_OK
            );
            z_session_drop((&mut client as *mut z_owned_session_t).cast::<z_moved_session_t>());
            z_session_drop((&mut peer as *mut z_owned_session_t).cast::<z_moved_session_t>());
        }
    }

    /// A liveliness get of `key` on `session` that `answered` counts, bounded by
    /// [`GET_TIMEOUT_MS`], and the code it answered.
    #[cfg(feature = "liveliness-get")]
    unsafe fn get_tokens(
        session: &z_owned_session_t,
        key: *const crate::abi::z_loaned_keyexpr_t,
        answered: &Answered,
    ) -> ZResult {
        use crate::abi::{z_moved_closure_reply_t, z_owned_closure_reply_t};
        use crate::liveliness::{
            z_liveliness_get, z_liveliness_get_options_default, z_liveliness_get_options_t,
        };
        // SAFETY: the closure and the options are locals handed on; the context outlives the get.
        unsafe {
            let mut closure = reply_closure(answered);
            let mut options: z_liveliness_get_options_t = std::mem::zeroed();
            z_liveliness_get_options_default(&mut options);
            options.timeout_ms = GET_TIMEOUT_MS;
            z_liveliness_get(
                z_session_loan(session),
                key,
                (&mut closure as *mut z_owned_closure_reply_t).cast::<z_moved_closure_reply_t>(),
                &mut options,
            )
        }
    }

    /// The liveliness get answers a session that is not there with `Z_ENULL`, letting go of its
    /// closure once and replying nothing. Turned red by a get the cooperative build does not hold,
    /// one that reads the slot of a session that is not there, or one that keeps its closure.
    #[cfg(feature = "liveliness-get")]
    #[test]
    fn the_liveliness_get_answers_a_session_that_is_not_there() {
        use crate::abi::z_view_keyexpr_t;
        use crate::keyexpr::{z_view_keyexpr_from_str, z_view_keyexpr_loan};
        use std::sync::atomic::Ordering::SeqCst;

        let answered = Answered::default();
        // SAFETY: the session is a zeroed local, the key a view of a local string.
        unsafe {
            let session: z_owned_session_t = std::mem::zeroed();
            let key = CString::new("wz/coop/alive").unwrap();
            let mut view: z_view_keyexpr_t = std::mem::zeroed();
            assert_eq!(z_view_keyexpr_from_str(&mut view, key.as_ptr()), Z_OK);
            assert_eq!(
                get_tokens(&session, z_view_keyexpr_loan(&view), &answered),
                Z_ENULL
            );
        }
        assert_eq!(answered.ended.load(SeqCst), 1, "let go of within the call");
        assert_eq!(answered.replies.load(SeqCst), 0);
    }

    /// A client's liveliness get through the doors is asked of the peer its link reaches and ends:
    /// the call answers `Z_OK` and the get's closure is let go of once, within the get's deadline
    /// and a bound that only names a stall. Whether the peer answers with its tokens is the
    /// answering end's (`interest-answer`), which this build's peer does not carry, so no count of
    /// replies is read. Turned red by a get the engine refuses, or one whose end never comes.
    #[cfg(feature = "liveliness-get")]
    #[test]
    fn a_clients_liveliness_get_is_asked_of_its_peer_and_ends() {
        use crate::abi::{z_moved_session_t, z_view_keyexpr_t};
        use crate::keyexpr::{z_view_keyexpr_from_str, z_view_keyexpr_loan};
        use std::sync::atomic::Ordering::SeqCst;

        let endpoint = format!(
            "[\"tcp/127.0.0.1:{}\"]",
            wz_runtime_tokio_test_support::free_port()
        );
        let asked: &'static Answered = Box::leak(Box::default());
        // SAFETY: every handle is a local of the test's, used on this thread and dropped by move.
        unsafe {
            let (code, mut peer) = open_stating(&[
                ("mode", "\"peer\"".to_owned()),
                ("listen/endpoints", endpoint.clone()),
            ]);
            assert_eq!(code, Z_OK, "the peer listens");
            let (code, mut client) = open_stating(&[
                ("mode", "\"client\"".to_owned()),
                ("connect/endpoints", endpoint),
            ]);
            assert_eq!(code, Z_OK, "the client reaches the peer");
            let key = CString::new("wz/coop/alive").unwrap();
            let mut view: z_view_keyexpr_t = std::mem::zeroed();
            assert_eq!(z_view_keyexpr_from_str(&mut view, key.as_ptr()), Z_OK);

            assert_eq!(get_tokens(&client, z_view_keyexpr_loan(&view), asked), Z_OK);
            let stall = std::time::Instant::now() + std::time::Duration::from_secs(20);
            while asked.ended.load(SeqCst) == 0 && std::time::Instant::now() < stall {
                std::thread::sleep(std::time::Duration::from_millis(10));
            }
            assert_eq!(asked.ended.load(SeqCst), 1, "the get ended once");
            z_session_drop((&mut client as *mut z_owned_session_t).cast::<z_moved_session_t>());
            z_session_drop((&mut peer as *mut z_owned_session_t).cast::<z_moved_session_t>());
        }
    }

    /// A session's liveliness get is answered with the session's own tokens on its key though no
    /// peer is linked, as zenoh's session answers it: one reply for the token on the key and none
    /// for the token off it, and none once that token was undeclared, the get ending once each
    /// time. Turned red by an open that states the cooperative engine's `liveliness_to_self` off,
    /// or a snapshot that asks the session's peers alone.
    #[cfg(feature = "liveliness-get")]
    #[test]
    fn a_sessions_liveliness_get_finds_its_own_token_until_it_goes() {
        use crate::abi::{
            z_moved_liveliness_token_t, z_moved_session_t, z_owned_liveliness_token_t,
            z_view_keyexpr_t,
        };
        use crate::keyexpr::{z_view_keyexpr_from_str, z_view_keyexpr_loan};
        use crate::liveliness::{z_liveliness_declare_token, z_liveliness_undeclare_token};
        use std::sync::atomic::Ordering::SeqCst;

        let endpoint = format!(
            "[\"tcp/127.0.0.1:{}\"]",
            wz_runtime_tokio_test_support::free_port()
        );
        // SAFETY: every handle is a local of the test's, used on this thread and dropped by move;
        // each get's context is 'static.
        unsafe {
            let (code, mut peer) = open_stating(&[
                ("mode", "\"peer\"".to_owned()),
                ("listen/endpoints", endpoint),
            ]);
            assert_eq!(code, Z_OK, "the peer listens");
            let view_of = |text: &CString| {
                let mut view: z_view_keyexpr_t = std::mem::zeroed();
                assert_eq!(z_view_keyexpr_from_str(&mut view, text.as_ptr()), Z_OK);
                view
            };
            let (on, off, asked) = (
                CString::new("wz/coop/self/a").unwrap(),
                CString::new("wz/coop/elsewhere").unwrap(),
                CString::new("wz/coop/self/**").unwrap(),
            );
            let (on, off, asked) = (view_of(&on), view_of(&off), view_of(&asked));
            let mut token: z_owned_liveliness_token_t = std::mem::zeroed();
            assert_eq!(
                z_liveliness_declare_token(
                    z_session_loan(&peer),
                    &mut token,
                    z_view_keyexpr_loan(&on),
                    std::ptr::null()
                ),
                Z_OK
            );
            let mut elsewhere: z_owned_liveliness_token_t = std::mem::zeroed();
            assert_eq!(
                z_liveliness_declare_token(
                    z_session_loan(&peer),
                    &mut elsewhere,
                    z_view_keyexpr_loan(&off),
                    std::ptr::null()
                ),
                Z_OK
            );

            let found: &'static Answered = Box::leak(Box::default());
            assert_eq!(get_tokens(&peer, z_view_keyexpr_loan(&asked), found), Z_OK);
            assert!(
                within_stall(|| found.ended.load(SeqCst) == 1),
                "the get ended"
            );
            assert_eq!(found.replies.load(SeqCst), 1, "the token on the key alone");

            assert_eq!(
                z_liveliness_undeclare_token(
                    (&mut token as *mut z_owned_liveliness_token_t)
                        .cast::<z_moved_liveliness_token_t>()
                ),
                Z_OK
            );
            let gone: &'static Answered = Box::leak(Box::default());
            assert_eq!(get_tokens(&peer, z_view_keyexpr_loan(&asked), gone), Z_OK);
            assert!(
                within_stall(|| gone.ended.load(SeqCst) == 1),
                "the second get ended"
            );
            assert_eq!(gone.replies.load(SeqCst), 0, "CONTROL: the token went");
            assert_eq!(
                z_liveliness_undeclare_token(
                    (&mut elsewhere as *mut z_owned_liveliness_token_t)
                        .cast::<z_moved_liveliness_token_t>()
                ),
                Z_OK
            );
            z_session_drop((&mut peer as *mut z_owned_session_t).cast::<z_moved_session_t>());
        }
    }

    /// A session's own put reaches its own subscriber inside the call, as zenoh-c's session
    /// delivers it when the open states nothing, and reaches none when the open states the
    /// `local-subscriber` policy off: both in this binary, the policy and not a build choosing.
    /// Turned red by an engine whose filter plane leaves the session's own subscribers out (no
    /// sample heard on the default open) or one that delivers past the policy (a sample heard on
    /// the open that states it off).
    #[cfg(feature = "local-subscriber")]
    #[test]
    fn a_sessions_own_put_reaches_its_own_subscriber_only_under_the_policy() {
        use crate::abi::{
            z_moved_bytes_t, z_moved_session_t, z_moved_subscriber_t, z_view_keyexpr_t,
        };
        use crate::keyexpr::{z_view_keyexpr_from_str, z_view_keyexpr_loan};
        use std::sync::atomic::Ordering::SeqCst;

        let key = CString::new("wz/coop/own").unwrap();
        for (stated, delivered) in [
            (None, 1),
            (Some(r#"{ policies: { "local-subscriber": "off" } }"#), 0),
        ] {
            let endpoint = format!(
                "[\"tcp/127.0.0.1:{}\"]",
                wz_runtime_tokio_test_support::free_port()
            );
            let mut entries = vec![
                ("mode", "\"peer\"".to_owned()),
                ("listen/endpoints", endpoint),
            ];
            if let Some(object) = stated {
                entries.push(("zext", object.to_owned()));
            }
            let heard: &'static Heard = Box::leak(Box::default());
            // SAFETY: every handle is a local of the test's, used on this thread and dropped by
            // move.
            unsafe {
                let (code, mut session) = open_stating(&entries);
                assert_eq!(code, Z_OK, "{stated:?}");
                let mut view: z_view_keyexpr_t = std::mem::zeroed();
                assert_eq!(z_view_keyexpr_from_str(&mut view, key.as_ptr()), Z_OK);
                let ke = z_view_keyexpr_loan(&view);
                let mut subscriber = subscribe(&session, ke, heard);
                let mut payload = payload_of(7);
                assert_eq!(
                    crate::put::z_put(
                        z_session_loan(&session),
                        ke,
                        (&mut payload as *mut crate::abi::z_owned_bytes_t)
                            .cast::<z_moved_bytes_t>(),
                        std::ptr::null_mut(),
                    ),
                    Z_OK
                );
                assert_eq!(heard.samples.load(SeqCst), delivered, "{stated:?}");
                if delivered > 0 {
                    assert_eq!(heard.bytes.load(SeqCst), 7);
                }
                assert_eq!(
                    crate::sub::z_undeclare_subscriber(
                        (&mut subscriber as *mut crate::abi::z_owned_subscriber_t)
                            .cast::<z_moved_subscriber_t>()
                    ),
                    Z_OK
                );
                z_session_drop(
                    (&mut session as *mut z_owned_session_t).cast::<z_moved_session_t>(),
                );
            }
        }
    }
}

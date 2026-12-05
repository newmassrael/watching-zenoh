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

use std::sync::{Arc, Condvar, Mutex, PoisonError};
use std::thread::JoinHandle;
use std::time::Duration;

use wz_capi_coop::arena::ArenaRefused;
use wz_capi_coop::open_plan::{CoopBuild, CoopChoices, PlanNotOpened, PlannedOpen};
use wz_capi_coop::{ComposedLinks, CoopDrive, CoopEngine, LeaseBesideRead, OpenError};
use wz_open_plan::open_plan::OpenRefusal;
use wz_open_plan::session_defaults::SessionDefaults;
use wz_session_core::publish_options::PublishOptions;
use wz_session_core::reply_acceptance::ReplyKeyDialect;
use wz_session_core::session_init_params::TxQueueConf;

use super::{plan_of, refusal_code, take_config};
use crate::abi::{z_moved_config_t, z_owned_session_t, Handle};
use crate::config::ConfigState;
use crate::result::{ZResult, Z_EINVAL, Z_ENETWORK, Z_OK};

/// What the host gives the engine: its sockets as the session's links, the clock that times them
/// and the random source a zid is minted from. `tcp/` links: the doors that would carry another
/// link are the tokio engine's until they move onto the port.
#[cfg(not(windows))]
mod host {
    use wz_capi_coop::ComposedLinks;

    type Made = wz_runtime_posix::links::PosixStreamLinks;
    pub(super) type Clock = wz_runtime_posix::PosixClock;
    pub(super) type Entropy = wz_runtime_posix::PosixEntropy;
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

    type Made = wz_runtime_posix::windows::links::WindowsStreamLinks;
    pub(super) type Clock = wz_runtime_posix::windows::WindowsClock;
    pub(super) type Entropy = wz_runtime_posix::windows::WindowsEntropy;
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

/// The thread that sends a session's keep-alives beside its read (`CoopEngine::lease_turn`), as
/// upstream zenoh's transmit task sends a link's KeepAlive apart from the receive task that calls
/// the callbacks (`io/zenoh-transport/src/unicast/universal/link.rs` @ `let message:
/// TransportMessage = KeepAlive.into();`): a callback that blocks past the lease leaves the peers
/// hearing the session. It ends when it is stopped, or when the session it turns is closed.
struct LeaseTask {
    /// Whether the task is to end, and the condition its wait between turns is woken on.
    stop: Arc<(Mutex<bool>, Condvar)>,
    thread: Mutex<Option<JoinHandle<()>>>,
}

impl LeaseTask {
    /// Start the turns of the keep-alives of `engine`'s session, or `None` where the host gives
    /// no thread.
    fn start(engine: EngineHold) -> Option<Self> {
        let stop = Arc::new((Mutex::new(false), Condvar::new()));
        let told = Arc::clone(&stop);
        let thread = std::thread::Builder::new()
            .name("wz-lease".to_owned())
            .spawn(move || {
                let (stopped, woken) = &*told;
                // A refused turn is a closed session, which owes no keep-alive any more.
                while let Ok(turn) = engine.lease_turn() {
                    let wait = Duration::from_millis(turn.next_in_ms.max(1));
                    let held = stopped.lock().unwrap_or_else(PoisonError::into_inner);
                    let (held, _) = woken
                        .wait_timeout_while(held, wait, |stopped| !*stopped)
                        .unwrap_or_else(PoisonError::into_inner);
                    if *held {
                        break;
                    }
                }
            })
            .ok()?;
        Some(Self {
            stop,
            thread: Mutex::new(Some(thread)),
        })
    }

    /// End the turns and wait for the thread to have ended, so no keep-alive is sent once this
    /// returns. Stopping a stopped task is nothing.
    fn stop(&self) {
        let (stopped, woken) = &*self.stop;
        *stopped.lock().unwrap_or_else(PoisonError::into_inner) = true;
        woken.notify_all();
        let thread = self
            .thread
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .take();
        if let Some(thread) = thread {
            let _ = thread.join();
        }
    }
}

impl Drop for LeaseTask {
    fn drop(&mut self) {
        self.stop();
    }
}

/// What the slot of a session holds: the engine's drive of the session, which closes it when it
/// is dropped.
pub(crate) struct SessionHandle {
    /// The session's keep-alives, sent beside its read; stopped before the drive, which is
    /// dropped after it, closes the session. `None` for a session whose read sends them.
    lease: Option<LeaseTask>,
    drive: CoopDrive<Links, host::Clock>,
    /// What the session applies itself above its links, as its open compiled it from the
    /// configuration: the QoS `qos/publication` gives each key.
    defaults: SessionDefaults,
}

impl SessionHandle {
    /// Stop the session's keep-alives and its read task and close its links. Closing a closed
    /// session is no error.
    pub(crate) fn close(&self) {
        if let Some(lease) = &self.lease {
            lease.stop();
        }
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
    /// The thread that sends the session's keep-alives beside its read did not start.
    LeaseTask,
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
            | Self::ReadTask
            | Self::LeaseTask => Z_ENETWORK,
            Self::Engine(OpenError::Arena(ArenaRefused::Limit { .. })) => Z_EINVAL,
            Self::Engine(OpenError::Arena(_)) => Z_ENETWORK,
            Self::Engine(_) => Z_EINVAL,
        }
    }
}

/// Open the session `cfg` states: everything the document decides, and every refusal, before
/// anything is bound or dialled.
fn open_config(cfg: Box<ConfigState>) -> Result<SessionHandle, NotOpened> {
    open_keeping(cfg, Some(LeaseBesideRead))
}

/// [`open_config`] with the keep-alives sent where `lease` says: beside the read, as zenoh-c's
/// are, or by the read, as zenoh-pico's are, which a test opens to read the difference.
fn open_keeping(
    cfg: Box<ConfigState>,
    lease: Option<LeaseBesideRead>,
) -> Result<SessionHandle, NotOpened> {
    let plan = plan_of::<CoopBuild>(&cfg).map_err(NotOpened::Read)?;
    drop(cfg);
    plan.admit_process_limits().map_err(NotOpened::Read)?;
    let choices = CoopChoices {
        // zenoh's own bounded queue and waits: the plan's snapshots, as the tokio engine's open
        // takes them.
        tx_queue: TxQueueConf::of_snapshot(&plan.session_policy, &plan.session_limits),
        idle_wait_ms: READ_WAIT_MS,
        // zenoh-c's peer ends what it sends a new peer with the initial interest's Final.
        initial_interest: true,
        reply_keys: ReplyKeyDialect::Zenoh,
        // The session runs on the host's clock, which no program moves.
        clock_moves: None,
        lease_beside_read: lease,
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
    // The keep-alives start with the read, beside it, where the session sends them there.
    let lease = lease
        .map(|_| LeaseTask::start(drive.engine_hold().clone()).ok_or(NotOpened::LeaseTask))
        .transpose()?;
    Ok(SessionHandle {
        lease,
        drive,
        defaults,
    })
}

#[cfg(test)]
mod tests {
    use std::ffi::CString;

    // A callback that blocks past the lease, against the keep-alives beside the read.
    mod blocked_callback;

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
        let peer = open_config(stating(&[
            ("mode", "\"peer\""),
            ("listen/endpoints", "[\"tcp/127.0.0.1:0\"]"),
        ]))
        .err();
        assert!(
            matches!(peer, Some(NotOpened::Read(OpenRefusal::RoleNotInBuild))),
            "{peer:?}"
        );
        assert_eq!(peer.map(|refused| refused.code()), Some(Z_EINVAL));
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
}

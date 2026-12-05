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
use wz_open_plan::open_plan::OpenRefusal;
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
            Self::Planned(PlanNotOpened::Arena(_)) => Z_EINVAL,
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
            Self::Engine(OpenError::Arena(ArenaRefused::Limit { .. })) => Z_EINVAL,
            Self::Engine(OpenError::Arena(_)) => Z_ENETWORK,
            Self::Engine(_) => Z_EINVAL,
        }
    }
}

/// Open the session `cfg` states: everything the document decides, and every refusal, before
/// anything is bound or dialled.
fn open_config(cfg: Box<ConfigState>) -> Result<SessionHandle, NotOpened> {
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
    };
    let planned = PlannedOpen::of(plan, choices).map_err(NotOpened::Planned)?;
    // What the session applies itself above its links (`PlannedOpen::session`) is read by the
    // doors that publish, which come onto this engine after the open.
    let engine = CoopEngine::open_with_policy(
        host::links(),
        host::clock(),
        host::entropy(),
        planned.config,
        planned.policy,
    )
    .map_err(NotOpened::Engine)?;
    let drive = CoopEngine::into_drive(engine);
    // zenoh-c's runtime drives a session from its open: a session whose read task cannot start
    // is one that could not be established, and is closed as the drive drops.
    drive.start_read_task().map_err(|_| NotOpened::ReadTask)?;
    Ok(SessionHandle { drive })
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
    }
}

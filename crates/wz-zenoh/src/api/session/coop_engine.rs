// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The cooperative engine's session (`engine-coop`, docs/design/tokio-engine-exit.md, T7): opened
//! from the configuration through the engine's factory of the open plan, as the tokio engine's is
//! through its own, over the host's sockets and clock, and driven by a read task and a keep-alive
//! thread beside it (the driver thread of 2.3). What the engine does not carry for this crate is
//! refused by name ([`not_carried`]), never taken and left undone.

use wz_capi_coop::open_plan::{CoopBuild, CoopChoices, PlanNotOpened, PlannedOpen};
use wz_capi_coop::{CoopDrive, CoopEngine, LeaseBesideRead, LeaseTask, OpenError, OpenKeyIds};
use wz_capi_port::{KeyHolds, SessionApi};
use wz_open_plan::open_plan::{EngineBuild, OpenPlan, SessionReach, StatedEndpoints};
use wz_open_plan::session_defaults::PromotedMessages;
use wz_session_core::policy::SessionPolicy;
use wz_session_core::policy_document::Resolved;
use wz_session_core::reply_acceptance::ReplyKeyDialect;
use wz_session_core::session_init_params::TxQueueConf;
use zenoh_config::wrappers::ZenohId;
use zenoh_protocol::core::WhatAmI;
use zenoh_result::ZResult;

use super::open_document;
use crate::api::{config::Config, key_expr::PrefixHold, Id};

/// What the host gives the engine: its sockets as the session's links, `tcp/` ones and, where the
/// build carries them (`transport_udp`), `udp/` ones; the clock that times them; and the random
/// source a zid is minted from.
#[cfg(not(windows))]
mod host {
    use wz_capi_coop::ComposedLinks;

    #[cfg(feature = "transport_udp")]
    type Made = wz_runtime_posix::links::PosixLinks;
    #[cfg(not(feature = "transport_udp"))]
    type Made = wz_runtime_posix::links::PosixStreamLinks;
    /// [`Made`], counted as the engine's sessions count the parts of a link.
    #[cfg(feature = "transport_udp")]
    type Counted = wz_runtime_posix::links::PosixLinks<wz_capi_coop::LinkCount>;
    #[cfg(not(feature = "transport_udp"))]
    type Counted = wz_runtime_posix::links::PosixStreamLinks<wz_capi_coop::LinkCount>;
    pub(super) type Links = <Counted as ComposedLinks>::Closed;
    pub(super) type Clock = wz_runtime_posix::PosixClock;

    /// Links bound on every IPv4 interface of the host; a dial to an IPv6 locator binds the
    /// unspecified IPv6 address, so both families are reached.
    pub(super) fn links() -> Links {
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

    pub(super) fn entropy() -> wz_runtime_posix::PosixEntropy {
        wz_runtime_posix::PosixEntropy
    }
}

/// [`host`] on Windows: Winsock's sockets, the performance counter and the system's generator.
#[cfg(windows)]
mod host {
    use wz_capi_coop::ComposedLinks;

    #[cfg(feature = "transport_udp")]
    type Made = wz_runtime_posix::windows::links::WindowsLinks;
    #[cfg(not(feature = "transport_udp"))]
    type Made = wz_runtime_posix::windows::links::WindowsStreamLinks;
    #[cfg(feature = "transport_udp")]
    type Counted = wz_runtime_posix::windows::links::WindowsLinks<wz_capi_coop::LinkCount>;
    #[cfg(not(feature = "transport_udp"))]
    type Counted = wz_runtime_posix::windows::links::WindowsStreamLinks<wz_capi_coop::LinkCount>;
    pub(super) type Links = <Counted as ComposedLinks>::Closed;
    pub(super) type Clock = wz_runtime_posix::windows::WindowsClock;

    /// See the POSIX host's.
    pub(super) fn links() -> Links {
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

    pub(super) fn entropy() -> wz_runtime_posix::windows::WindowsEntropy {
        wz_runtime_posix::windows::WindowsEntropy
    }
}

/// The longest the read task waits for a link to have something to read before it steps the
/// session, in milliseconds: it returns as soon as something is there, so the bound paces only the
/// steps of a session with nothing to read, as the zenoh-c ABI's session over this engine does.
const READ_WAIT_MS: u32 = 100;

/// What a session of this crate applies itself of the keys only a session applies, on this
/// engine: none yet. A document that states one of them otherwise than its default is refused by
/// the key (`open_document::refuse_unmapped`); a shared-memory key is acted on by nothing in a
/// build without shared memory, as upstream's built so ignores it.
const SESSION_REACH: SessionReach = SessionReach {
    publication_qos: false,
    shared_memory: cfg!(feature = "shared-memory"),
    promotion: PromotedMessages::NONE,
};

/// A session on the cooperative engine: the drive that closes it when it is dropped, and the
/// thread that sends its keep-alives beside its read.
pub(super) struct CoopSession {
    /// Declared first, so it is dropped first: the keep-alives stop before the drive closes the
    /// session.
    lease: LeaseTask,
    drive: CoopDrive<host::Links, host::Clock>,
    /// The policies the session runs under, as its open resolved them and the engine holds them.
    policy: SessionPolicy,
}

impl CoopSession {
    /// Open the session the configuration describes under `snapshot`, the policies and the
    /// limits the open resolved (`Config::resolve_policies`), with the id it stands on.
    pub(super) fn open(config: &Config, snapshot: Resolved) -> ZResult<(Self, ZenohId)> {
        let expanded = config.0.clone().expanded();
        let mode = expanded.mode();
        // The router node is the tokio engine's alone: announcing the role over a session that
        // does not forward between its faces would be the silent fallback this refuses.
        if mode == WhatAmI::Router {
            bail!("`mode` = \"router\": the cooperative engine does not run a router");
        }
        let zid = expanded.id();
        let role = open_document::role_of(mode);
        let stated = StatedEndpoints {
            connect: open_document::connect_endpoints(&expanded, mode)?,
            listen: Vec::new(),
        };
        let document = open_document::document_of(&expanded, role, &zid)?;
        open_document::refuse_repeated_ids(&document)?;
        let plan =
            OpenPlan::resolve_under::<CoopBuild>(role, stated, Some(&document.to_string()), |_| {
                snapshot
            })
            .map_err(open_document::refusal_error)?;
        plan.refuse_uncarried_south(role, CoopBuild::CARRIES.router_node)
            .map_err(open_document::refusal_error)?;
        open_document::refuse_unmapped::<CoopBuild>(&plan.ignored, &document, SESSION_REACH)?;
        plan.admit_process_limits()
            .map_err(open_document::refusal_error)?;
        // Upstream's build with shared memory offers it on every link unless the document turns
        // it off; this engine's session in this crate offers none, so it says so.
        if cfg!(feature = "shared-memory") && plan.shm.enabled {
            bail!(
                "`transport/shared_memory/enabled` = true: the cooperative engine does not carry \
                 shared memory for this session; set it to false"
            );
        }
        // The engine says which endpoint did not answer by its row, and upstream names the list
        // it was told to dial: an open that was only to dial says so in upstream's words.
        let dialled =
            (!plan.connect.is_empty() && plan.listen.is_empty() && plan.groups.is_empty())
                .then(|| open_document::peers_text(&expanded, mode));
        let choices = CoopChoices {
            tx_queue: TxQueueConf::of_snapshot(&plan.session_policy, &plan.session_limits),
            idle_wait_ms: READ_WAIT_MS,
            // Upstream's peer ends what it sends a new peer with the initial interest's Final.
            initial_interest: true,
            reply_keys: ReplyKeyDialect::Zenoh,
            liveliness_to_self: None,
            clock_moves: None,
            // Upstream sends the keep-alives from each link's transmit task, apart from the task
            // that calls the callbacks, so a callback that blocks does not starve the lease.
            lease_beside_read: Some(LeaseBesideRead),
        };
        let PlannedOpen { config, policy, .. } =
            PlannedOpen::of(plan, choices).map_err(|refused| match refused {
                PlanNotOpened::Refused(refusal) => open_document::refusal_error(refusal),
                other => zerror!("this configuration cannot be opened: {other:?}").into(),
            })?;
        let engine = CoopEngine::open_with_key_ids(
            host::links(),
            host::clock(),
            host::entropy(),
            config,
            policy,
            OpenKeyIds::none(),
        )
        .map_err(|error| open_error(error, dialled))?;
        let drive = CoopEngine::into_drive(engine);
        // A session whose read task cannot start is one that could not be established; the
        // drive closes it as it drops.
        drive
            .start_read_task()
            .map_err(|refused| zerror!("the session's read task did not start: {refused:?}"))?;
        let lease = drive
            .start_lease_task()
            .ok_or_else(|| zerror!("the session's keep-alive thread did not start"))?;
        let zid = ZenohId::try_from(drive.engine_ref().session_zid().as_slice())
            .map_err(|error| zerror!("the engine's zid is not one zenoh holds: {error}"))?;
        Ok((
            Self {
                lease,
                drive,
                policy,
            },
            zid,
        ))
    }

    pub(super) fn is_closed(&self) -> bool {
        self.drive.is_closed()
    }

    /// Stop the keep-alives and the read task and close the links. Closing a closed session is no
    /// error.
    pub(super) fn close(&self) {
        self.lease.stop();
        self.drive.close();
    }

    pub(super) fn policy(&self) -> &SessionPolicy {
        &self.policy
    }

    /// The next entity id, or `None` once the engine has handed out every `u32` one.
    pub(super) fn next_entity_id(&self) -> Option<Id> {
        SessionApi::next_entity_id(self.drive.engine_ref())
    }

    /// The id and the announced role of every established peer, the role in its 2-bit wire form
    /// (0 router, 1 peer, 2 client), read through the port.
    pub(super) fn peer_identities(&self) -> Vec<(Vec<u8>, u8)> {
        let mut peers = Vec::new();
        wz_capi_port::each_peer(self.drive.engine_ref(), |peer| {
            peers.push((peer.zid.as_slice().to_vec(), peer.whatami));
        });
        peers
    }

    /// Declare `keyexpr` on the session, as the tokio engine's session declares one: `None` once
    /// the engine has no entity id left, which names the key whole.
    pub(super) fn acquire_keyexpr(&self, keyexpr: &str) -> ZResult<Option<PrefixHold>> {
        match SessionApi::acquire_keyexpr(self.drive.engine_ref(), keyexpr) {
            Ok(hold) => Ok(Some(PrefixHold {
                expr_id: hold.mapping_id(),
                row: hold.row().map(|row| row.to_bits()),
            })),
            Err(wz_capi_port::Refusal::NoEntityId) => Ok(None),
            Err(refused) => {
                Err(zerror!("the engine refused a key expression declaration: {refused}").into())
            }
        }
    }

    /// Let go of `hold` by its row, which the engine counts a declaration's holders in.
    pub(super) fn release_keyexpr(&self, hold: PrefixHold) {
        if let Some(row) = hold
            .row
            .and_then(wz_session_core::session_tables::KeyexprHandle::from_bits)
        {
            KeyHolds::release_keyexpr(self.drive.engine_ref(), row);
        }
    }

    /// The locators the session listens on, as the engine lists them.
    #[cfg(any(feature = "unstable", feature = "internal"))]
    pub(super) fn listen_locators(&self) -> Vec<String> {
        SessionApi::listen_locators(self.drive.engine_ref())
    }
}

/// The refusal of what the session's engine does not carry for this crate, named by `what`: a
/// call that would otherwise be taken and do nothing.
pub(super) fn not_carried(what: &str) -> zenoh_result::Error {
    zerror!("the cooperative engine does not carry {what} for this session").into()
}

/// An open that was carried out and failed: in upstream's words where the session was only to
/// dial and reached none of its endpoints, and by the engine's refusal otherwise.
fn open_error(error: OpenError, dialled: Option<String>) -> zenoh_result::Error {
    match (error, dialled) {
        (OpenError::Unreachable(_), Some(peers)) => {
            zerror!("Unable to connect to any of {}! ", peers).into()
        }
        (error, _) => zerror!("the session could not be opened: {:?}", error).into(),
    }
}

#[cfg(test)]
mod tests {
    use std::time::{Duration, Instant};

    use zenoh_core::Wait;

    use crate::api::config::Config;

    /// A loopback port nothing holds, below every platform's ephemeral range, so a session that
    /// listens on port 0 is never handed it between the choice and the use; each number is handed
    /// out once, as the tests of a process run side by side.
    fn free_port() -> u16 {
        use std::sync::atomic::{AtomicU16, Ordering};

        static HANDED_OUT: AtomicU16 = AtomicU16::new(0);
        let start = 30_000 + (std::process::id() % 2_000) as u16;
        (0..2_000)
            .map(|_| start + HANDED_OUT.fetch_add(1, Ordering::Relaxed) % 2_000)
            .find(|port| std::net::TcpListener::bind(("127.0.0.1", *port)).is_ok())
            .expect("a free port below the ephemeral range")
    }

    /// A peer that looks for nobody, listening on `listen` and dialling `connect`.
    fn peer(listen: &str, connect: &str) -> Config {
        Config::from_json5(&format!(
            r#"{{ mode: "peer",
                  listen: {{ endpoints: [{listen}] }},
                  connect: {{ endpoints: [{connect}] }},
                  scouting: {{ multicast: {{ enabled: false }} }} }}"#
        ))
        .expect("a configuration zenoh reads")
    }

    /// The ids `session` sees as peers, once it sees one or after five seconds.
    fn peers_of(session: &crate::Session) -> Vec<String> {
        let deadline = Instant::now() + Duration::from_secs(5);
        loop {
            let peers: Vec<String> = session
                .info()
                .peers_zid()
                .wait()
                .map(|zid| zid.to_string())
                .collect();
            if !peers.is_empty() || Instant::now() > deadline {
                return peers;
            }
            std::thread::sleep(Duration::from_millis(20));
        }
    }

    /// Two sessions of the engine, one that listens and one that dials it, each see the other by
    /// the id it opened with, and each closes. Turned red by an open that starts no read task (the
    /// dial is never answered) or a peer list read off anything but the engine's faces.
    #[test]
    fn two_sessions_of_the_engine_open_and_see_each_other() {
        let endpoint = format!(r#""tcp/127.0.0.1:{}""#, free_port());
        let listener = crate::open(peer(&endpoint, ""))
            .wait()
            .expect("the listening peer opens");
        let dialler = crate::open(peer("", &endpoint))
            .wait()
            .expect("the dialling peer opens");
        assert_ne!(listener.zid(), dialler.zid());
        assert_eq!(peers_of(&dialler), vec![listener.zid().to_string()]);
        assert_eq!(peers_of(&listener), vec![dialler.zid().to_string()]);
        dialler.close().wait().expect("closes");
        listener.close().wait().expect("closes");
        assert!(dialler.is_closed() && listener.is_closed());
    }

    /// What the engine does not run is refused by name and opens nothing: the router role, and a
    /// namespace, which a build of the engine without its decorator reads and does not apply.
    #[test]
    fn a_role_or_a_key_the_engine_does_not_carry_is_refused_by_name() {
        let router = Config::from_json5(
            r#"{ mode: "router", listen: { endpoints: ["tcp/127.0.0.1:0"] },
                 scouting: { multicast: { enabled: false } } }"#,
        )
        .expect("a configuration zenoh reads");
        let refused = crate::open(router)
            .wait()
            .err()
            .expect("a router is refused");
        assert!(
            refused.to_string().contains("`mode` = \"router\""),
            "{refused}"
        );
        let namespaced = Config::from_json5(
            r#"{ mode: "peer", namespace: "lab", listen: { endpoints: ["tcp/127.0.0.1:0"] },
                 scouting: { multicast: { enabled: false } } }"#,
        )
        .expect("a configuration zenoh reads");
        let refused = crate::open(namespaced)
            .wait()
            .err()
            .expect("a namespace is refused");
        assert!(refused.to_string().contains("namespace"), "{refused}");
    }

    /// An entity the engine does not carry for this crate yet is refused by its kind, on a session
    /// that is open, and not declared to do nothing.
    #[test]
    fn an_entity_the_engine_does_not_carry_is_refused_by_its_kind() {
        let session = crate::open(peer(r#""tcp/127.0.0.1:0""#, ""))
            .wait()
            .expect("a peer opens alone");
        let refused = session
            .declare_subscriber("lab/a")
            .callback(|_| {})
            .wait()
            .err()
            .expect("a subscriber is refused");
        assert!(refused.to_string().contains("a subscriber"), "{refused}");
        let refused = session
            .put("lab/a", "x")
            .wait()
            .err()
            .expect("a put is refused");
        assert!(refused.to_string().contains("a publication"), "{refused}");
    }
}

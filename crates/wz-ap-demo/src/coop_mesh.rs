// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The mesh run-modes (`--peer <listen>`, `--client-node <listen>`) on the zenoh API over the
//! cooperative engine, which `--coop-engine` asks in place of the tokio one (`runner::run_peer`)
//! in a build with `engine-coop`.
//!
//! One session is the node: a peer, or a client that binds its listen endpoints before it dials
//! its router, as upstream's `start_client` does (`zenoh/src/net/runtime/orchestrator.rs` @
//! `async fn start_client(&self) -> ZResult<()> {`). It listens on every endpoint of its list and
//! dials every `--connect` endpoint; the engine routes between its faces as upstream's peer does.
//! Its application is the tokio mesh's: `--publish` puts a marker on its key each tick,
//! `--subscribe` declares a subscriber whose samples it counts, and `--unsubscribe-after-data`
//! retracts that subscriber once a sample came. The lines are the tokio mesh's where the zenoh API
//! answers the same question; what only the tokio forwarder counts (link-states, graph edges, the
//! peers a publisher learned) has no line here.
//!
//! What the arguments ask that this run does not carry is refused by its flag before the session
//! opens ([`CoopMesh::refused`]); each refusal is a debt of docs/design/tokio-engine-exit.md, T9.

use std::io;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::Duration;

use wz::zenoh_family::zenoh;
use zenoh::{Config, Session, Wait};

use crate::args::{NodeTimestamping, TransportTuning};
use crate::coop_demo::{
    json_list, json_text, locator_of, tokio_engine_refusal, tuning_is_carried, tuning_members,
    ConnectPhase, TUNING_NOT_CARRIED,
};

/// The cadence of the mesh's application, the tokio mesh's: a publishing node puts each tick, and
/// every node reads what its subscriber was handed.
const APP_TICK: Duration = Duration::from_millis(250);

/// The payload a publishing node puts, the tokio mesh's marker.
const MESH_DATA: &str = "wz-mesh-data";

/// The flags of the tokio mesh this run does not carry yet, in the order its arm reads them. Each
/// is a debt of T9: a key of the configuration this run writes, or a door of the tokio forwarder
/// the zenoh API has no counterpart of.
pub(crate) const UNCARRIED_FLAGS: [&str; 52] = [
    "--aggregation-subscribers",
    "--aggregation-publishers",
    "--autoconnect",
    "--autoconnect-strategy",
    "--interest-timeout",
    "--gateway-south",
    "--acl-deny",
    "--downsample",
    "--downsample-freq",
    "--downsample-link-protocol",
    "--downsample-interface",
    "--max-payload",
    "--config-queryable",
    "--config-writable",
    "--config-write-permit",
    "--no-admin-read",
    "--metadata",
    "--session-lifecycle",
    "--node-declaration",
    "--put-key",
    "--put-payload",
    "--del-key",
    "--max-links",
    "--max-sessions",
    "--accept-pending",
    "--accept-timeout-ms",
    "--qos",
    "--lowlatency",
    "--compression",
    "--shm",
    "--express-high",
    "--low",
    "--tls-cert",
    "--tls-key",
    "--tls-mtls",
    "--tls-ca",
    "--tls-connect-cert",
    "--tls-connect-key",
    "--quic-cert",
    "--quic-key",
    "--quic-ca",
    "--scout-listen",
    "--scout-autoconnect",
    "--scout-autoconnect-strategy",
    "--scout-addr",
    "--scout-iface",
    "--scout-ttl",
    "--connect-exit-on-failure",
    "--listen-timeout",
    "--listen-exit-on-failure",
    "--listen-retry",
    "--drop-future-timestamp",
];

/// The flags that state a peer's start window (`scouting/delay` under
/// `open/return_conditions/connect_scouted`), which the cooperative open does not hold a peer for.
const START_WINDOW_FLAGS: [&str; 2] = ["--scouting-delay", "--connect-scouted"];

/// The flags of `args` this run does not carry ([`UNCARRIED_FLAGS`], then the start window's),
/// in the tables' order.
pub(crate) fn uncarried_flags(args: &[String]) -> Vec<&'static str> {
    UNCARRIED_FLAGS
        .iter()
        .chain(START_WINDOW_FLAGS.iter())
        .copied()
        .filter(|flag| args.iter().any(|arg| arg == flag))
        .collect()
}

/// What the mesh run was asked, as `main` read it from the arguments.
pub(crate) struct CoopMesh {
    /// The endpoints the node listens on (`--peer` or `--client-node`).
    pub(crate) listen: Vec<String>,
    /// The endpoints the node dials (`--connect`).
    pub(crate) connect: Vec<String>,
    /// Whether the node is a client (`--client-node`) rather than a peer (`--peer`).
    pub(crate) as_client: bool,
    /// `--zid`: the node's id; `None` leaves the engine's draw, as a zenoh node's is.
    pub(crate) zid: Option<Vec<u8>>,
    /// `--peer-mode linkstate`: wz's link-state peer extension, which only the tokio forwarder
    /// runs.
    pub(crate) linkstate: bool,
    /// `--publish`: the key the node puts its marker on each tick.
    pub(crate) publish: Option<String>,
    /// `--subscribe`: the key the node declares a subscriber on.
    pub(crate) subscribe: Option<String>,
    /// `--unsubscribe-after-data`: retract the subscriber once a sample came.
    pub(crate) unsubscribe_after_data: bool,
    /// `--batch-size`, `--lease-ms` and the rest of the transport's tuning.
    pub(crate) tuning: TransportTuning,
    /// `--timestamping`.
    pub(crate) timestamping: NodeTimestamping,
    /// `--connect-retry` and `--connect-timeout`.
    pub(crate) connect_phase: ConnectPhase,
    /// The flags of the tokio mesh the arguments gave ([`uncarried_flags`]).
    pub(crate) uncarried: Vec<&'static str>,
}

impl CoopMesh {
    /// The name of the mode the arguments asked, for the lines that refuse it.
    fn mode_flag(&self) -> &'static str {
        if self.as_client {
            "--client-node"
        } else {
            "--peer"
        }
    }

    /// Why the arguments ask what this run does not carry, one line each; empty when it carries
    /// all of it.
    pub(crate) fn refused(&self) -> Vec<String> {
        let mut refused: Vec<String> = self.uncarried.iter().map(|f| (*f).to_owned()).collect();
        if self.linkstate {
            refused.push(String::from(
                "--peer-mode linkstate (wz's link-state peer extension runs on the tokio forwarder \
                 alone)",
            ));
        }
        if !tuning_is_carried(&self.tuning) {
            refused.push(String::from(TUNING_NOT_CARRIED));
        }
        if self.listen.is_empty() {
            refused.push(format!(
                "{} with no endpoint to listen on",
                self.mode_flag()
            ));
        }
        // Upstream's client with nothing to dial and no scouting does not start
        // (`zenoh/src/net/runtime/orchestrator.rs` @
        // `bail!("No peer specified and multicast scouting deactivated!")`), and this run scouts
        // for nobody.
        if self.as_client && self.connect.is_empty() {
            refused.push(String::from(
                "--client-node with no --connect (a client dials its router)",
            ));
        }
        refused
    }

    /// The configuration the node opens with: its role, the endpoints it listens on and dials,
    /// scouting for nobody, its id where `--zid` names one, the tuning and the connect phase where
    /// the arguments state them, and the timestamping they state.
    pub(crate) fn config(&self) -> io::Result<Config> {
        let invalid = |message: String| io::Error::new(io::ErrorKind::InvalidInput, message);
        let listen: Vec<String> = self.listen.iter().map(|e| locator_of(e)).collect();
        let listen: Vec<&str> = listen.iter().map(String::as_str).collect();
        let connect: Vec<String> = self.connect.iter().map(|e| locator_of(e)).collect();
        let connect: Vec<&str> = connect.iter().map(String::as_str).collect();
        let mode = if self.as_client { "client" } else { "peer" };
        let mut members: Vec<(&str, String)> = vec![
            ("mode", json_text(mode)),
            ("listen/endpoints", json_list(&listen)),
            ("connect/endpoints", json_list(&connect)),
            ("scouting/multicast/enabled", "false".to_owned()),
        ];
        if let Some(zid) = &self.zid {
            let id = zenoh::session::ZenohId::try_from(zid.as_slice())
                .map_err(|e| invalid(format!("--zid is no node id: {e}")))?;
            members.push(("id", json_text(&id.to_string())));
        }
        members.extend(tuning_members(&self.tuning));
        members.extend(self.connect_phase.members());
        if let Some(on) = self.timestamping.stated() {
            members.push(("timestamping/enabled", on.to_string()));
        }
        let mut config = Config::default();
        for (key, value) in members {
            config
                .insert_json5(key, &value)
                .map_err(|e| invalid(format!("{key} = {value}: {e}")))?;
        }
        Ok(config)
    }
}

/// The line the tokio mesh names where the node is reached and what it dials: the address of the
/// first locator its ports got, or of the first endpoint as written when it lists none.
pub(crate) fn listening_line(
    locators: &[String],
    listen: &[String],
    dialing: usize,
    publishing: bool,
    subscribing: bool,
) -> String {
    let first = locators
        .first()
        .cloned()
        .or_else(|| listen.first().map(|e| locator_of(e)))
        .unwrap_or_default();
    // A locator's metadata and configuration are no part of where it is reached.
    let reached = first.split(['?', '#']).next().unwrap_or(&first);
    let address = reached
        .split_once('/')
        .map_or(reached, |(_, address)| address);
    let doing = match (publishing, subscribing) {
        (true, true) => " (publishing + subscribing)",
        (true, false) => " (publishing)",
        (false, true) => " (subscribing)",
        (false, false) => "",
    };
    format!(
        "wz-ap-demo peer: listening on {address}; dialing {dialing} configured peer(s) on the \
         cooperative engine{doing}"
    )
}

/// Whether a publishing node's key has a subscriber, as the publisher last read it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Interest {
    /// No subscriber was read yet.
    Unseen,
    /// A subscriber was read.
    Learned,
    /// The subscriber read before is gone.
    Withdrawn,
}

/// What the mesh's ticks told so far, and what a tick tells next from what it read off the
/// session ([`Self::step`]): the decisions of [`MeshApp::tick`] apart from the session, so they
/// are a function of the readings.
#[derive(Debug)]
struct MeshTell {
    interest: Interest,
    told_received: usize,
}

impl MeshTell {
    /// Nothing told yet.
    const fn new() -> Self {
        Self {
            interest: Interest::Unseen,
            told_received: 0,
        }
    }

    /// The lines a tick tells from what it read, and whether it retracts the subscriber now.
    /// `matching` is the publisher's reading of its subscribers, `None` on a node that publishes
    /// nothing: the first subscriber read is told, and the loss of the subscribers once read. The
    /// samples the subscriber was handed are told where their count rose. The subscriber is
    /// retracted once a sample came where `retract_after_data` asks it (`--unsubscribe-after-data`
    /// and a subscriber still declared).
    fn step(
        &mut self,
        matching: Option<bool>,
        received: usize,
        retract_after_data: bool,
    ) -> (Vec<String>, bool) {
        let mut lines = Vec::new();
        match (self.interest, matching) {
            (Interest::Unseen, Some(true)) => {
                self.interest = Interest::Learned;
                lines.push(String::from(
                    "wz-ap-demo peer: publisher learned subscriber interest (a matching \
                     subscriber)",
                ));
            }
            (Interest::Learned, Some(false)) => {
                self.interest = Interest::Withdrawn;
                lines.push(String::from(
                    "wz-ap-demo peer: publisher subscriber interest withdrawn",
                ));
            }
            _ => {}
        }
        if received > self.told_received {
            self.told_received = received;
            lines.push(format!(
                "wz-ap-demo peer: received mesh data ({received} push(es))"
            ));
        }
        (lines, retract_after_data && received > 0)
    }
}

/// The mesh's application on one session: the marker it puts, the subscriber whose samples it
/// counts, and what each tick tells ([`MeshTell`]).
pub(crate) struct MeshApp {
    publisher: Option<zenoh::pubsub::Publisher<'static>>,
    subscriber: Option<zenoh::pubsub::Subscriber<()>>,
    subscribed: Option<String>,
    unsubscribe_after_data: bool,
    received: Arc<AtomicUsize>,
    tell: MeshTell,
}

impl MeshApp {
    /// Declare on `session` the publisher and the subscriber the mesh asks; the lines of what was
    /// declared come back beside it.
    pub(crate) fn declare(
        session: &Session,
        publish: Option<&str>,
        subscribe: Option<&str>,
        unsubscribe_after_data: bool,
    ) -> io::Result<(Self, Vec<String>)> {
        let mut lines = Vec::new();
        let publisher = publish
            .map(|key| {
                session
                    .declare_publisher(key.to_owned())
                    .wait()
                    .map_err(io::Error::other)
            })
            .transpose()?;
        let received = Arc::new(AtomicUsize::new(0));
        let subscriber = subscribe
            .map(|key| {
                let counted = received.clone();
                session
                    .declare_subscriber(key.to_owned())
                    .callback(move |_sample: zenoh::sample::Sample| {
                        counted.fetch_add(1, Ordering::Relaxed);
                    })
                    .wait()
                    .map_err(io::Error::other)
            })
            .transpose()?;
        if let Some(key) = subscribe {
            lines.push(format!("wz-ap-demo peer: declared subscriber {key}"));
        }
        let app = MeshApp {
            publisher,
            subscriber,
            subscribed: subscribe.map(str::to_owned),
            unsubscribe_after_data,
            received,
            tell: MeshTell::new(),
        };
        Ok((app, lines))
    }

    /// The samples the subscriber was handed so far.
    pub(crate) fn received(&self) -> usize {
        self.received.load(Ordering::Relaxed)
    }

    /// One tick of the application: the marker put, then what [`MeshTell::step`] tells of the
    /// publisher's reading of its subscribers and of the samples counted, and the subscriber
    /// retracted where it decides so. The lines of what changed come back.
    pub(crate) fn tick(&mut self) -> Vec<String> {
        let mut lines = Vec::new();
        let matching = self.publisher.as_ref().map(|publisher| {
            if let Err(e) = publisher.put(MESH_DATA).wait() {
                lines.push(format!(
                    "wz-ap-demo peer: the put on {} was refused: {e}",
                    publisher.key_expr()
                ));
            }
            publisher
                .matching_status()
                .wait()
                .is_ok_and(|status| status.matching())
        });
        let retract_after_data = self.unsubscribe_after_data && self.subscriber.is_some();
        let (told, retract) = self
            .tell
            .step(matching, self.received(), retract_after_data);
        lines.extend(told);
        if let Some(subscriber) = retract.then(|| self.subscriber.take()).flatten() {
            let key = self.subscribed.as_deref().unwrap_or_default();
            match subscriber.undeclare().wait() {
                Ok(()) => lines.push(format!("wz-ap-demo peer: undeclared subscriber {key}")),
                Err(e) => lines.push(format!(
                    "wz-ap-demo peer: the subscriber {key} could not be undeclared: {e}"
                )),
            }
        }
        lines
    }
}

/// Run the mesh node `mesh` asks until the shutdown signal, as the tokio mesh does on its own
/// engine.
pub(crate) async fn run(mesh: CoopMesh) -> io::Result<()> {
    if let Some(why) = tokio_engine_refusal() {
        return Err(io::Error::new(io::ErrorKind::Unsupported, why));
    }
    let refused = mesh.refused();
    if !refused.is_empty() {
        return Err(io::Error::new(
            io::ErrorKind::Unsupported,
            format!("the cooperative mesh does not carry {}", refused.join(", ")),
        ));
    }
    let session = zenoh::open(mesh.config()?)
        .wait()
        .map_err(io::Error::other)?;
    log::info!("wz-ap-demo peer: zid {}", session.zid());
    let locators: Vec<String> = session
        .info()
        .locators()
        .wait()
        .iter()
        .map(ToString::to_string)
        .collect();
    log::info!(
        "{}",
        listening_line(
            &locators,
            &mesh.listen,
            mesh.connect.len(),
            mesh.publish.is_some(),
            mesh.subscribe.is_some(),
        )
    );
    let (mut app, declared) = MeshApp::declare(
        &session,
        mesh.publish.as_deref(),
        mesh.subscribe.as_deref(),
        mesh.unsubscribe_after_data,
    )?;
    for line in declared {
        log::info!("{line}");
    }
    let shutdown = crate::shutdown::shutdown_signal();
    tokio::pin!(shutdown);
    let mut tick = tokio::time::interval(APP_TICK);
    loop {
        tokio::select! {
            biased;
            () = &mut shutdown => break,
            _ = tick.tick() => {
                for line in app.tick() {
                    log::info!("{line}");
                }
            }
        }
    }
    log::info!(
        "wz-ap-demo peer: shutdown; {} data push(es) received",
        app.received()
    );
    drop(app);
    session.close().wait().map_err(io::Error::other)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn words(words: &[&str]) -> Vec<String> {
        words.iter().map(|w| (*w).to_owned()).collect()
    }

    fn read(config: &Config, key: &str) -> String {
        config
            .get_json(key)
            .unwrap_or_else(|e| panic!("{key}: {e}"))
    }

    fn mesh(listen: &[&str], connect: &[&str], as_client: bool) -> CoopMesh {
        CoopMesh {
            listen: words(listen),
            connect: words(connect),
            as_client,
            zid: None,
            linkstate: false,
            publish: None,
            subscribe: None,
            unsubscribe_after_data: false,
            tuning: TransportTuning::default(),
            timestamping: NodeTimestamping::default(),
            connect_phase: ConnectPhase::default(),
            uncarried: Vec::new(),
        }
    }

    /// A peer listens on every endpoint of its list and dials every `--connect` endpoint, a
    /// scheme-less address read as tcp, scouting for nobody; with the build's tuning and nothing
    /// stated it writes nothing more. Turned red by an endpoint dropped or written to the
    /// other list, or a role other than the peer's.
    #[test]
    fn a_peer_listens_on_its_list_and_dials_its_peers() {
        let peer = mesh(
            &["127.0.0.1:7447", "udp/127.0.0.1:7448"],
            &["tcp/127.0.0.1:7449", "127.0.0.1:7450"],
            false,
        );
        assert!(peer.refused().is_empty(), "{:?}", peer.refused());
        let config = peer.config().expect("configures");
        assert_eq!(read(&config, "mode"), r#""peer""#);
        assert_eq!(
            read(&config, "listen/endpoints"),
            r#"["tcp/127.0.0.1:7447","udp/127.0.0.1:7448"]"#
        );
        assert_eq!(
            read(&config, "connect/endpoints"),
            r#"["tcp/127.0.0.1:7449","tcp/127.0.0.1:7450"]"#
        );
        assert_eq!(read(&config, "scouting/multicast/enabled"), "false");
        let default = Config::default();
        for key in [
            "transport/link/tx/lease",
            "transport/link/tx/batch_size",
            "connect/retry",
            "timestamping/enabled",
        ] {
            assert_eq!(read(&config, key), read(&default, key), "{key}");
        }
    }

    /// A client node is a client that listens as well as it dials its router. Turned red by the
    /// client's role written as a peer's, or its listen endpoints dropped.
    #[test]
    fn a_client_node_is_a_client_that_listens_and_dials_its_router() {
        let node = mesh(&["127.0.0.1:7451"], &["127.0.0.1:7447"], true);
        assert!(node.refused().is_empty(), "{:?}", node.refused());
        let config = node.config().expect("configures");
        assert_eq!(read(&config, "mode"), r#""client""#);
        assert_eq!(
            read(&config, "listen/endpoints"),
            r#"["tcp/127.0.0.1:7451"]"#
        );
        assert_eq!(
            read(&config, "connect/endpoints"),
            r#"["tcp/127.0.0.1:7447"]"#
        );
    }

    /// A stated id, connect phase and timestamping reach their keys. Turned red by any of them
    /// left unwritten, which opens the node under upstream's defaults while the operator stated
    /// others.
    #[test]
    fn a_stated_id_connect_phase_and_timestamping_are_written() {
        let mut node = mesh(&["127.0.0.1:7447"], &[], false);
        node.zid = Some(vec![0xa1, 0x02]);
        node.connect_phase = ConnectPhase {
            retry: Some(wz::runtime_tokio::retry_period::RetryPolicy {
                period_init_ms: 100,
                period_max_ms: 800,
                period_increase_factor: 2.0,
            }),
            timeout: Some(wz::runtime_tokio::startup_phase::PhaseBudget::from_ms(1500)),
        };
        node.timestamping = NodeTimestamping::from_argv(&words(&["--timestamping", "true"]))
            .expect("a stated timestamping");
        let config = node.config().expect("configures");
        let id = zenoh::session::ZenohId::try_from([0xa1, 0x02].as_slice()).expect("an id");
        assert_eq!(read(&config, "id"), json_text(&id.to_string()));
        assert_eq!(read(&config, "connect/timeout_ms"), "1500");
        let mut stated = Config::default();
        stated
            .insert_json5(
                "connect/retry",
                "{ period_init_ms: 100, period_max_ms: 800, period_increase_factor: 2.0 }",
            )
            .expect("a retry schedule");
        assert_eq!(
            read(&config, "connect/retry"),
            read(&stated, "connect/retry")
        );
        assert_eq!(read(&config, "timestamping/enabled"), "true");
    }

    /// An id that is no zenoh id is refused before anything opens.
    #[test]
    fn a_zid_that_is_no_zenoh_id_is_refused() {
        let mut node = mesh(&["127.0.0.1:7447"], &[], false);
        node.zid = Some(Vec::new());
        assert!(node.config().is_err());
    }

    /// Each flag of the tokio mesh this run does not carry is refused by its name, in the table's
    /// order, and a command line of carried flags refuses none (the CONTROL). Turned red by a
    /// flag read and dropped, which would run a node without what its operator asked.
    #[test]
    fn a_flag_of_the_tokio_mesh_is_refused_by_name() {
        assert!(uncarried_flags(&words(&[
            "--coop-engine",
            "--peer",
            "127.0.0.1:0",
            "--connect",
            "127.0.0.1:7447",
            "--publish",
            "demo/mesh",
            "--subscribe",
            "demo/mesh",
            "--unsubscribe-after-data",
            "--zid",
            "a1",
        ]))
        .is_empty());
        assert_eq!(
            uncarried_flags(&words(&[
                "--peer",
                "127.0.0.1:0",
                "--scouting-delay",
                "0",
                "--max-payload",
                "8",
                "--acl-deny",
                "demo/**",
            ])),
            vec!["--acl-deny", "--max-payload", "--scouting-delay"]
        );
        for flag in UNCARRIED_FLAGS.iter().chain(START_WINDOW_FLAGS.iter()) {
            let mut node = mesh(&["127.0.0.1:0"], &[], false);
            node.uncarried = uncarried_flags(&words(&["--peer", "127.0.0.1:0", flag]));
            assert_eq!(node.refused(), vec![(*flag).to_owned()]);
        }
    }

    /// The link-state extension, a tuning the configuration does not carry, a mode with nothing to
    /// listen on and a client node with nothing to dial are each refused by name.
    #[test]
    fn what_the_cooperative_mesh_cannot_open_is_refused_by_name() {
        let mut linkstate = mesh(&["127.0.0.1:0"], &[], false);
        linkstate.linkstate = true;
        assert!(linkstate.refused()[0].starts_with("--peer-mode linkstate"));
        let mut tuned = mesh(&["127.0.0.1:0"], &[], false);
        tuned.tuning.lease_ms += 1_000;
        assert!(tuned.refused().is_empty(), "a lease is carried");
        tuned.tuning.tx_queue.expiry_keeps_session = !tuned.tuning.tx_queue.expiry_keeps_session;
        assert_eq!(tuned.refused(), vec![TUNING_NOT_CARRIED.to_owned()]);
        let deaf = mesh(&[], &["127.0.0.1:7447"], false);
        assert_eq!(deaf.refused(), vec!["--peer with no endpoint to listen on"]);
        let lone = mesh(&["127.0.0.1:0"], &[], true);
        assert_eq!(
            lone.refused(),
            vec!["--client-node with no --connect (a client dials its router)"]
        );
    }

    /// The listening line names the address of the first locator the node's ports got, the
    /// endpoint as written where none was listed, as the tokio mesh names it, which the legs read
    /// the port from. Turned red by the transport left in the address or a locator's metadata
    /// kept.
    #[test]
    fn the_listening_line_names_where_the_node_is_reached() {
        let line = listening_line(
            &words(&["tcp/127.0.0.1:41000?iface=lo", "tcp/10.0.0.1:41000"]),
            &words(&["127.0.0.1:0"]),
            2,
            true,
            false,
        );
        assert_eq!(
            line,
            "wz-ap-demo peer: listening on 127.0.0.1:41000; dialing 2 configured peer(s) on the \
             cooperative engine (publishing)"
        );
        assert!(
            listening_line(&[], &words(&["127.0.0.1:7447"]), 0, false, true)
                .starts_with("wz-ap-demo peer: listening on 127.0.0.1:7447; dialing 0 ")
        );
    }

    /// A publishing node tells the first subscriber it reads and the loss of the subscribers once
    /// read, each once, and a node that publishes nothing tells neither. Turned red by an edge told
    /// at every tick, a withdrawal told before anything was learned, or a reading of no publisher
    /// told as one.
    #[test]
    fn the_publishers_reading_is_told_at_its_edges() {
        let learned =
            "wz-ap-demo peer: publisher learned subscriber interest (a matching subscriber)";
        let withdrawn = "wz-ap-demo peer: publisher subscriber interest withdrawn";
        let mut tell = MeshTell::new();
        let told: Vec<Vec<String>> = [false, true, true, false, false, true]
            .into_iter()
            .map(|matching| tell.step(Some(matching), 0, false).0)
            .collect();
        let none: Vec<String> = Vec::new();
        assert_eq!(
            told,
            vec![
                none.clone(),
                vec![learned.to_owned()],
                none.clone(),
                vec![withdrawn.to_owned()],
                none.clone(),
                none.clone(),
            ],
            "nothing before a subscriber, each edge once, nothing after the withdrawal"
        );
        let mut silent = MeshTell::new();
        for _ in 0..3 {
            assert_eq!(silent.step(None, 0, false), (none.clone(), false));
        }
    }

    /// The samples counted are told where the count rose, with the count, after the publisher's
    /// line of the same tick. Turned red by a count told at every tick or not at all, or a tick's
    /// lines in another order.
    #[test]
    fn the_samples_are_told_where_their_count_rose() {
        let mut tell = MeshTell::new();
        assert!(tell.step(None, 0, false).0.is_empty(), "CONTROL: no sample");
        assert_eq!(
            tell.step(Some(true), 2, false).0,
            vec![
                "wz-ap-demo peer: publisher learned subscriber interest (a matching subscriber)"
                    .to_owned(),
                "wz-ap-demo peer: received mesh data (2 push(es))".to_owned(),
            ]
        );
        assert!(tell.step(Some(true), 2, false).0.is_empty(), "no rise");
        assert_eq!(
            tell.step(Some(true), 3, false).0,
            vec!["wz-ap-demo peer: received mesh data (3 push(es))".to_owned()]
        );
    }

    /// The subscriber is retracted once a sample came and the mesh asks it, never before a sample
    /// and never where it is not asked (no `--unsubscribe-after-data`, or retracted already).
    /// Turned red by a retraction before data or one that ignores what the tick was asked.
    #[test]
    fn the_subscriber_is_retracted_once_a_sample_came_where_asked() {
        let mut tell = MeshTell::new();
        assert!(!tell.step(None, 0, true).1, "no sample yet");
        assert!(tell.step(None, 1, true).1, "a sample came");
        assert!(!tell.step(None, 2, false).1, "not asked");
        let mut unasked = MeshTell::new();
        assert!(!unasked.step(None, 5, false).1, "CONTROL: never asked");
    }
}

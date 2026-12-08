// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The sessions of a `--sessions` document on the zenoh API over the cooperative engine, which
//! `--coop-engine` beside the document asks in place of the tokio engine's
//! (`crate::sessions_run`) in a build with `engine-coop`.
//!
//! Each session is one zenoh session opened from a configuration made of its entry: a client or
//! a peer that dials its endpoints once, or a peer that listens and holds as many sessions as its
//! entry admits. It prints the lines the tokio run prints (`crate::sessions_run`, "What a
//! session prints"), and its driver plays the roles the two engines share
//! (`crate::sessions_driver::port`).
//!
//! A listening session is one session with a face for each node that dialled it, as upstream's
//! is, and plays its driver once on that session; the tokio run plays it once on each link it
//! accepted. What a document asks that this run does not carry is refused by key path before
//! anything opens (`crate::sessions::BuildCapabilities`); each refusal is a row of the
//! sessions table of docs/design/tokio-engine-exit.md, T9.

use std::collections::BTreeSet;
use std::time::Duration;

use tokio::sync::watch;
use wz::runtime_tokio::session_glue::SessionZid;
use wz::runtime_tokio::zid_hex::zid_to_zenoh_hex;
use wz::zenoh_family::zenoh;
use zenoh::internal::runtime::ZRuntime;
use zenoh::{Config, Session, Wait};

use crate::args::ScoutSocketArgs;
use crate::coop_demo::{json_list, json_text};
use crate::sessions::{Mode, SessionLink, SessionSpec};
use crate::sessions_driver::DriverEntry;
use crate::sessions_run::{stopped, SessionEnd};

/// How often a session looks at the nodes it reaches.
const WATCH_PERIOD: Duration = Duration::from_millis(100);

/// The link a session of this run holds.
#[derive(Debug, Clone, Copy)]
enum Link<'a> {
    /// Dial these endpoints, once, and hold the first that answers.
    Dials(&'a [String]),
    /// Listen on this endpoint, holding at most so many sessions.
    Listens {
        endpoint: &'a str,
        max_sessions: usize,
    },
}

impl<'a> Link<'a> {
    /// The link of `link`, or why this run does not carry it.
    fn of(link: &'a SessionLink) -> Result<Self, &'static str> {
        match link {
            SessionLink::Connect { endpoints } => Ok(Link::Dials(endpoints)),
            SessionLink::Listen {
                endpoint,
                max_sessions,
            } => Ok(Link::Listens {
                endpoint,
                max_sessions: *max_sessions,
            }),
            SessionLink::Group { .. } => {
                Err("a multicast session is not carried on the cooperative engine")
            }
        }
    }
}

/// The configuration a session opens with: named `zid`, in its mode, on its link, scouting for
/// nobody, and answering the Scouts of the group `scouting` names when it is to be found. A
/// dialling session tries once and fails when no endpoint answers, as the tokio run's does,
/// whatever its mode's default would retry.
fn config_of(
    link: Link<'_>,
    mode: Mode,
    zid: &str,
    scouting: Option<&ScoutSocketArgs>,
) -> Result<Config, String> {
    let mut members: Vec<(&str, String)> =
        vec![("id", json_text(zid)), ("mode", json_text(mode.as_str()))];
    match link {
        Link::Dials(endpoints) => {
            let endpoints: Vec<&str> = endpoints.iter().map(String::as_str).collect();
            members.push(("connect/endpoints", json_list(&endpoints)));
            members.push(("listen/endpoints", json_list(&[])));
            members.push(("connect/timeout_ms", "0".to_owned()));
            members.push(("connect/exit_on_failure", "true".to_owned()));
        }
        Link::Listens {
            endpoint,
            max_sessions,
        } => {
            members.push(("listen/endpoints", json_list(&[endpoint])));
            members.push(("connect/endpoints", json_list(&[])));
            members.push(("transport/unicast/max_sessions", max_sessions.to_string()));
        }
    }
    match scouting {
        // The group is joined to answer on it alone: an empty autoconnect dials no node the
        // session would otherwise find there, as the tokio run's responder dials none.
        Some(socket) => {
            members.push(("scouting/multicast/enabled", "true".to_owned()));
            members.push(("scouting/multicast/listen", "true".to_owned()));
            members.push(("scouting/multicast/autoconnect", "[]".to_owned()));
            if let Some(address) = socket.address {
                members.push((
                    "scouting/multicast/address",
                    json_text(&address.to_string()),
                ));
            }
            if let Some(interface) = &socket.interface {
                members.push(("scouting/multicast/interface", json_text(interface)));
            }
            if let Some(ttl) = socket.ttl {
                members.push(("scouting/multicast/ttl", ttl.to_string()));
            }
        }
        None => members.push(("scouting/multicast/enabled", "false".to_owned())),
    }
    let mut config = Config::default();
    for (key, value) in members {
        config
            .insert_json5(key, &value)
            .map_err(|e| format!("{key} = {value}: {e}"))?;
    }
    Ok(config)
}

/// Where a listening session is reached, as its READY line names it: the locators its ports got
/// (`info().locators()`), a port the document named as 0 being the one the host chose. A session
/// that lists none, as a port bound to every address does on a host whose only addresses are its
/// loopback ones, which upstream's list leaves out, is named by the endpoint as written.
fn listening_on(locators: &[String], endpoint: &str) -> String {
    if locators.is_empty() {
        endpoint.to_owned()
    } else {
        locators.join(" ")
    }
}

/// The nodes `session` holds a transport to, whatever each is, by their printed id: a client
/// that dialled a listening peer is one, as each link the tokio run accepts is.
fn nodes(session: &Session) -> BTreeSet<String> {
    session
        .info()
        .transports()
        .wait()
        .map(|transport| transport.zid().to_string())
        .collect()
}

/// Run one session of the document until it ends, or until the process is told to stop.
pub(crate) async fn run_session(
    spec: SessionSpec,
    zid: SessionZid,
    stop: watch::Receiver<bool>,
) -> SessionEnd {
    let name = spec.name.clone();
    let end = serve_session(&spec, zid, stop).await;
    if end == SessionEnd::Closed {
        eprintln!("wz-ap-demo session {name}: closed");
    }
    end
}

async fn serve_session(
    spec: &SessionSpec,
    zid: SessionZid,
    mut stop: watch::Receiver<bool>,
) -> SessionEnd {
    let name = spec.name.as_str();
    let failed = |why: &str| {
        eprintln!("wz-ap-demo session {name}: failed: {why}");
        SessionEnd::Failed
    };
    let link = match Link::of(&spec.link) {
        Ok(link) => link,
        Err(why) => return failed(why),
    };
    let config = match config_of(
        link,
        spec.mode,
        &zid_to_zenoh_hex(&zid),
        spec.scouting.as_ref(),
    ) {
        Ok(config) => config,
        Err(why) => return failed(&why),
    };
    let opening = ZRuntime::Application
        .spawn_blocking(move || zenoh::open(config).wait().map_err(|e| e.to_string()));
    let session = tokio::select! {
        opened = opening => match opened {
            Ok(Ok(session)) => session,
            Ok(Err(why)) => return failed(&why),
            Err(lost) => return failed(&format!("the open did not finish: {lost}")),
        },
        () = stopped(&mut stop) => return SessionEnd::Closed,
    };
    let mode = spec.mode.as_str();
    // What the session's Hello names: the ports it listens on, none for one that dials.
    let advertised = match link {
        Link::Dials(endpoints) => {
            eprintln!(
                "wz-ap-demo session {name}: READY {mode} unicast connected to {} peer {}",
                endpoints.join(" "),
                nodes(&session)
                    .into_iter()
                    .next()
                    .unwrap_or_else(|| "unknown".to_owned())
            );
            Vec::new()
        }
        Link::Listens { endpoint, .. } => {
            let locators: Vec<String> = session
                .info()
                .locators()
                .wait()
                .iter()
                .map(ToString::to_string)
                .collect();
            eprintln!(
                "wz-ap-demo session {name}: READY {mode} unicast listening on {}",
                listening_on(&locators, endpoint)
            );
            locators
        }
    };
    // The open bound and joined the group, and fails when the host refuses its socket, so a Scout
    // sent from here on is answered.
    if spec.scouting.is_some() {
        eprintln!(
            "wz-ap-demo session {name}: SCOUT RESPONDER answering as {mode} advertising {advertised:?}"
        );
    }
    let end = watch_nodes(
        name,
        &session,
        &spec.driver,
        matches!(link, Link::Dials(_)),
        stop,
    )
    .await;
    let closing = session.clone();
    match ZRuntime::Application
        .spawn_blocking(move || closing.close().wait())
        .await
    {
        Ok(Ok(())) => {}
        Ok(Err(why)) => eprintln!("wz-ap-demo session {name}: close: {why}"),
        Err(lost) => eprintln!("wz-ap-demo session {name}: close did not finish: {lost}"),
    }
    end
}

/// Play the driver on `session` and follow the nodes it reaches: a dialling session ends once
/// the node it reached is gone, a listening one says each node that arrives and leaves, until
/// the process is told to stop.
async fn watch_nodes(
    name: &str,
    session: &Session,
    driver: &[DriverEntry],
    dials: bool,
    mut stop: watch::Receiver<bool>,
) -> SessionEnd {
    let roles = crate::sessions_driver::start(name, session, driver);
    let mut known = BTreeSet::new();
    let mut watch = tokio::time::interval(WATCH_PERIOD);
    let end = loop {
        tokio::select! {
            () = stopped(&mut stop) => break SessionEnd::Closed,
            _ = watch.tick() => {
                let now = nodes(session);
                if dials {
                    if now.is_empty() && !known.is_empty() {
                        eprintln!("wz-ap-demo session {name}: ended (the node it reached is gone)");
                        break SessionEnd::Ended;
                    }
                } else {
                    for zid in now.difference(&known) {
                        eprintln!("wz-ap-demo session {name}: accepted {zid}");
                    }
                    for zid in known.difference(&now) {
                        eprintln!("wz-ap-demo session {name}: accepted {zid} ended (it is gone)");
                    }
                }
                known = now;
            }
        }
    };
    if !dials && end == SessionEnd::Closed {
        for zid in &known {
            eprintln!("wz-ap-demo session {name}: accepted {zid} closed");
        }
    }
    // A role holds a clone of the session: end every one before the session closes.
    for role in &roles {
        role.abort();
    }
    for role in roles {
        let _ = role.await;
    }
    end
}

#[cfg(test)]
mod tests {
    use super::*;

    fn read(config: &Config, key: &str) -> String {
        config
            .get_json(key)
            .unwrap_or_else(|e| panic!("{key}: {e}"))
    }

    /// A dialling session names its endpoints and tries them once; a listening one names its
    /// endpoint and its limit and dials none; each carries its mode and id and scouts for nobody.
    /// Turned red by an endpoint written to the other list, a mode or a limit left out, or a
    /// dial left to retry as a peer's default does.
    #[test]
    fn the_configuration_carries_the_mode_the_link_and_the_id() {
        let endpoints = [
            "tcp/10.0.0.1:7447".to_owned(),
            "tcp/10.0.0.2:7447".to_owned(),
        ];
        let dial =
            config_of(Link::Dials(&endpoints), Mode::Peer, "a1b2", None).expect("configures");
        assert_eq!(read(&dial, "mode"), r#""peer""#);
        assert_eq!(read(&dial, "id"), r#""a1b2""#);
        assert_eq!(
            read(&dial, "connect/endpoints"),
            r#"["tcp/10.0.0.1:7447","tcp/10.0.0.2:7447"]"#
        );
        assert_eq!(read(&dial, "listen/endpoints"), "[]");
        assert_eq!(read(&dial, "connect/timeout_ms"), "0");
        assert_eq!(read(&dial, "connect/exit_on_failure"), "true");
        assert_eq!(read(&dial, "scouting/multicast/enabled"), "false");

        let listen = config_of(
            Link::Listens {
                endpoint: "tcp/127.0.0.1:7447",
                max_sessions: 3,
            },
            Mode::Client,
            "c3",
            None,
        )
        .expect("configures");
        assert_eq!(read(&listen, "mode"), r#""client""#);
        assert_eq!(
            read(&listen, "listen/endpoints"),
            r#"["tcp/127.0.0.1:7447"]"#
        );
        assert_eq!(read(&listen, "connect/endpoints"), "[]");
        assert_eq!(read(&listen, "transport/unicast/max_sessions"), "3");
        assert_eq!(read(&listen, "scouting/multicast/enabled"), "false");
    }

    /// A session to be found answers on the group its document names, with the interface and
    /// the hop limit it names, and dials no node it finds there: its autoconnect is the empty
    /// list, which differs from the default's. A group left unnamed is zenoh's default one. Turned
    /// red by a key of the block left out, or by a session that would dial what it scouts.
    #[test]
    fn a_session_to_be_found_answers_on_its_group_and_dials_nobody() {
        let endpoint = Link::Listens {
            endpoint: "tcp/127.0.0.1:0",
            max_sessions: 1,
        };
        let socket = ScoutSocketArgs {
            address: Some("224.0.0.99:7000".parse().expect("a socket")),
            interface: Some("lo".to_owned()),
            ttl: Some(2),
        };
        let found = config_of(endpoint, Mode::Peer, "a1", Some(&socket)).expect("configures");
        assert_eq!(read(&found, "scouting/multicast/enabled"), "true");
        assert_eq!(read(&found, "scouting/multicast/listen"), "true");
        assert_eq!(
            read(&found, "scouting/multicast/address"),
            r#""224.0.0.99:7000""#
        );
        assert_eq!(read(&found, "scouting/multicast/interface"), r#""lo""#);
        assert_eq!(read(&found, "scouting/multicast/ttl"), "2");
        let mut nobody = Config::default();
        nobody
            .insert_json5("scouting/multicast/autoconnect", "[]")
            .expect("a key zenoh reads");
        let dials_nobody = read(&nobody, "scouting/multicast/autoconnect");
        assert_eq!(read(&found, "scouting/multicast/autoconnect"), dials_nobody);
        assert_ne!(
            read(&Config::default(), "scouting/multicast/autoconnect"),
            dials_nobody,
            "CONTROL: the default dials what it finds"
        );

        let unnamed = config_of(
            endpoint,
            Mode::Peer,
            "a1",
            Some(&ScoutSocketArgs::default()),
        )
        .expect("configures");
        assert_eq!(
            read(&unnamed, "scouting/multicast/address"),
            read(&Config::default(), "scouting/multicast/address")
        );
        assert_eq!(read(&unnamed, "scouting/multicast/listen"), "true");
    }

    /// A listener is named by the locators its ports got, each once in their order, and by the
    /// endpoint as written when it lists none. Turned red by the endpoint printed beside or
    /// instead of the locators, or an empty name for a session that lists none.
    #[test]
    fn a_listener_is_named_by_the_locators_its_ports_got() {
        let got = [
            "tcp/192.0.2.7:41234".to_owned(),
            "tcp/198.51.100.3:41234".to_owned(),
        ];
        assert_eq!(
            listening_on(&got, "tcp/0.0.0.0:0"),
            "tcp/192.0.2.7:41234 tcp/198.51.100.3:41234"
        );
        assert_eq!(
            listening_on(&got[..1], "tcp/192.0.2.7:0"),
            "tcp/192.0.2.7:41234"
        );
        assert_eq!(listening_on(&[], "tcp/0.0.0.0:7447"), "tcp/0.0.0.0:7447");
    }

    /// A listening peer that a client alone reached is Established and says the client among the
    /// nodes it accepted, as the tokio engine's session is Established once its handshake is
    /// done whatever the node; a session alone is neither, and one whose client closed is not
    /// Established again. Turned red by either read off the routers and the peers alone, which
    /// leave a client out.
    #[test]
    fn a_listening_peer_reached_by_a_client_alone_is_established() {
        use crate::sessions_driver::port::DriverSession;
        use std::time::Instant;
        fn within(what: &str, holds: impl Fn() -> bool) {
            // Past a lease, so a face let go by its lease rather than by the close still counts.
            let until = Instant::now() + Duration::from_secs(20);
            while !holds() {
                assert!(Instant::now() < until, "{what}");
                std::thread::sleep(Duration::from_millis(20));
            }
        }
        let open = |config: Config| zenoh::open(config).wait().expect("opens");
        let listens = Link::Listens {
            endpoint: "tcp/127.0.0.1:0",
            max_sessions: 1,
        };
        let listener = open(config_of(listens, Mode::Peer, "e5a1", None).expect("configures"));
        assert!(!listener.is_established(), "a session alone has no node");
        assert!(nodes(&listener).is_empty());
        let endpoints: Vec<String> = listener
            .info()
            .locators()
            .wait()
            .iter()
            .map(ToString::to_string)
            .collect();
        assert!(!endpoints.is_empty(), "the listener names the port it got");
        let client = open(
            config_of(Link::Dials(&endpoints), Mode::Client, "e5a2", None).expect("configures"),
        );
        within(
            "the listener reached by a client alone is Established",
            || listener.is_established(),
        );
        assert_eq!(nodes(&listener), BTreeSet::from(["e5a2".to_owned()]));
        assert!(client.is_established(), "the client reached the listener");
        client.close().wait().expect("closes");
        within(
            "the listener whose client closed is not Established",
            || !listener.is_established(),
        );
        listener.close().wait().expect("closes");
    }

    /// A group is no link this run holds. Turned red by a group session reaching the open.
    #[test]
    fn a_group_is_not_a_link_of_this_run() {
        let group = SessionLink::Group {
            endpoint: "udp/224.0.0.224:7446".to_owned(),
            join_interval_ms: 1_000,
            lease_ms: 10_000,
        };
        assert!(Link::of(&group).is_err());
        let listen = SessionLink::Listen {
            endpoint: "tcp/127.0.0.1:7447".to_owned(),
            max_sessions: 2,
        };
        assert!(matches!(
            Link::of(&listen),
            Ok(Link::Listens {
                endpoint: "tcp/127.0.0.1:7447",
                max_sessions: 2
            })
        ));
    }
}

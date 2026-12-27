// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The sessions of a `--sessions` document on the zenoh API over the cooperative engine, which
//! `--coop-engine` beside the document asks in place of the tokio engine's
//! (`crate::sessions_run`) in a build with `engine-coop`.
//!
//! Each session is one zenoh session opened from a configuration made of its entry: a client or
//! a peer that dials its endpoints once, a peer that listens and holds as many sessions as its
//! entry admits, or a peer that joins a multicast group. It prints the lines the tokio run prints
//! (`crate::sessions_run`, "What a session prints"), and its driver plays the roles the two engines
//! share (`crate::sessions_driver::port`). A group whose link is lost is joined again by the engine,
//! which tells the program nothing of it but its members leaving and arriving: the tokio run's
//! lines of a lost link and its joins again have no line here.
//!
//! A listening session is one session with a face for each node that dialled it, as upstream's
//! is, and plays its driver once on that session; the tokio run plays it once on each link it
//! accepted. What a document asks that the zenoh crate of this build has no link for is refused by
//! key path before anything opens (`crate::sessions::BuildCapabilities`).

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
use crate::sessions_access::{access_line, AccessSpec};
use crate::sessions_driver::DriverEntry;
use crate::sessions_run::{stopped, SessionEnd, SessionLines};

/// How often a session looks at the nodes it reaches.
const WATCH_PERIOD: Duration = Duration::from_millis(100);

/// The link a session of this run holds.
#[derive(Debug, Clone, Copy)]
pub(crate) enum Link<'a> {
    /// Dial these endpoints, once, and hold the first that answers.
    Dials(&'a [String]),
    /// Listen on this endpoint, holding at most so many sessions.
    Listens {
        endpoint: &'a str,
        max_sessions: usize,
    },
    /// Join this group, telling it the session's Join at this interval, a member silent for the
    /// lease being gone, held to the policy the document states for it.
    Joins {
        endpoint: &'a str,
        join_interval_ms: u64,
        lease_ms: u64,
        access: Option<&'a AccessSpec>,
    },
}

impl<'a> Link<'a> {
    /// The link `spec` asks for.
    fn of(spec: &'a SessionSpec) -> Self {
        match &spec.link {
            SessionLink::Connect { endpoints } => Link::Dials(endpoints),
            SessionLink::Listen {
                endpoint,
                max_sessions,
            } => Link::Listens {
                endpoint,
                max_sessions: *max_sessions,
            },
            SessionLink::Group {
                endpoint,
                join_interval_ms,
                lease_ms,
            } => Link::Joins {
                endpoint,
                join_interval_ms: *join_interval_ms,
                lease_ms: *lease_ms,
                access: spec.access.as_ref(),
            },
        }
    }

    /// How the session comes to the nodes it reaches.
    fn reach(self) -> Reach {
        match self {
            Link::Dials(_) => Reach::Dials,
            Link::Listens { .. } => Reach::Accepts,
            Link::Joins { .. } => Reach::Joins,
        }
    }
}

/// How a session comes to the nodes it reaches, which decides what it says of one that arrives or
/// leaves.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Reach {
    Dials,
    Accepts,
    Joins,
}

impl Reach {
    /// What a session that reached `known` and now reaches `now` says of it, those that arrived
    /// first. One that dialled says nothing: its READY line named the node, and its end says it is
    /// gone.
    fn change_lines(self, known: &BTreeSet<String>, now: &BTreeSet<String>) -> Vec<String> {
        let (arrived, left) = (now.difference(known), known.difference(now));
        match self {
            Reach::Dials => Vec::new(),
            Reach::Accepts => arrived
                .map(|zid| format!("accepted {zid}"))
                .chain(left.map(|zid| format!("accepted {zid} ended (it is gone)")))
                .collect(),
            Reach::Joins => arrived
                .map(|zid| format!("peer arrived {zid}"))
                .chain(left.map(|zid| format!("peer lost {zid} (it is gone)")))
                .collect(),
        }
    }
}

/// The batch a group is told, zenoh-pico's, as the tokio run's group is (`sessions_run`'s
/// `group_params`): a member of zenoh-pico's own batch and this one admit each other.
const GROUP_BATCH: &str = "2048";

/// The access rules that deny `acl_deny` on every message plane, in both flows, for every subject,
/// as `--acl-deny` does (`crate::sessions_access::deny_policy`).
pub(crate) fn denying(acl_deny: &str) -> String {
    format!(
        r#"{{ enabled: true, default_permission: "allow",
              rules: [{{ id: "denied", permission: "deny", flows: ["ingress", "egress"],
                         messages: ["put", "delete", "declare_subscriber", "query",
                                    "declare_queryable", "reply", "liveliness_token",
                                    "declare_liveliness_subscriber", "liveliness_query"],
                         key_exprs: [{}] }}],
              subjects: [{{ id: "anyone" }}],
              policies: [{{ rules: ["denied"], subjects: ["anyone"] }}] }}"#,
        json_text(acl_deny)
    )
}

/// The configuration a session opens with: named `zid`, in its mode, on its link, scouting for
/// nobody, and answering the Scouts of the group `scouting` names when it is to be found. A
/// dialling session tries once and fails when no endpoint answers, as the tokio run's does,
/// whatever its mode's default would retry.
pub(crate) fn config_of(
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
        Link::Joins {
            endpoint,
            join_interval_ms,
            lease_ms,
            access,
        } => {
            members.push(("listen/endpoints", json_list(&[endpoint])));
            members.push(("connect/endpoints", json_list(&[])));
            members.push((
                "transport/multicast/join_interval",
                join_interval_ms.to_string(),
            ));
            members.push(("transport/link/tx/lease", lease_ms.to_string()));
            members.push(("transport/link/tx/batch_size", GROUP_BATCH.to_owned()));
            if let Some(access) = access {
                members.push(("access_control", denying(&access.acl_deny)));
                // Off is the policy's value in every build; only a build that can hold a group to
                // its rules reads it on, and one that cannot refused the block.
                if access.govern_multicast {
                    members.push(("zext/policies/govern-multicast", json_text("on")));
                }
            }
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
    let lines = SessionLines::on_stderr(&spec.name);
    let end = serve_session(&lines, &spec, zid, stop).await;
    if end == SessionEnd::Closed {
        lines.say("closed");
    }
    end
}

async fn serve_session(
    lines: &SessionLines,
    spec: &SessionSpec,
    zid: SessionZid,
    mut stop: watch::Receiver<bool>,
) -> SessionEnd {
    let failed = |why: &str| {
        lines.say(&format!("failed: {why}"));
        SessionEnd::Failed
    };
    let link = Link::of(spec);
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
            lines.say(&format!(
                "READY {mode} unicast connected to {} peer {}",
                endpoints.join(" "),
                nodes(&session)
                    .into_iter()
                    .next()
                    .unwrap_or_else(|| "unknown".to_owned())
            ));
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
            lines.say(&format!(
                "READY {mode} unicast listening on {}",
                listening_on(&locators, endpoint)
            ));
            locators
        }
        Link::Joins {
            endpoint, access, ..
        } => {
            if let Some(access) = access {
                lines.say(&access_line(&access.acl_deny, access.govern_multicast));
            }
            lines.say(&format!("READY {mode} multicast joined {endpoint}"));
            Vec::new()
        }
    };
    // The open bound and joined the group, and fails when the host refuses its socket, so a Scout
    // sent from here on is answered.
    if spec.scouting.is_some() {
        lines.say(&format!(
            "SCOUT RESPONDER answering as {mode} advertising {advertised:?}"
        ));
    }
    let end = watch_nodes(lines, &session, &spec.driver, link.reach(), stop).await;
    // The last handle goes with the close: a session let go of closes itself, which blocks, and
    // the sessions share one thread that may not.
    match ZRuntime::Application
        .spawn_blocking(move || session.close().wait())
        .await
    {
        Ok(Ok(())) => {}
        Ok(Err(why)) => lines.say(&format!("close: {why}")),
        Err(lost) => lines.say(&format!("close did not finish: {lost}")),
    }
    end
}

/// Play the driver on `session` and follow the nodes it reaches: a dialling session ends once
/// the node it reached is gone, a listening one and a group's say each node that arrives and
/// leaves, until the process is told to stop.
pub(crate) async fn watch_nodes(
    lines: &SessionLines,
    session: &Session,
    driver: &[DriverEntry],
    reach: Reach,
    mut stop: watch::Receiver<bool>,
) -> SessionEnd {
    let roles = crate::sessions_driver::start(lines, session, driver);
    let mut known = BTreeSet::new();
    let mut watch = tokio::time::interval(WATCH_PERIOD);
    let end = loop {
        tokio::select! {
            () = stopped(&mut stop) => break SessionEnd::Closed,
            _ = watch.tick() => {
                let now = nodes(session);
                for line in reach.change_lines(&known, &now) {
                    lines.say(&line);
                }
                if reach == Reach::Dials && now.is_empty() && !known.is_empty() {
                    lines.say("ended (the node it reached is gone)");
                    break SessionEnd::Ended;
                }
                known = now;
            }
        }
    };
    if reach == Reach::Accepts && end == SessionEnd::Closed {
        for zid in &known {
            lines.say(&format!("accepted {zid} closed"));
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
        use zenoh::test_support::World;
        wz_runtime_tokio_test_support::seeds::each_seed(|seed| {
            let world = World::seeded(seed);
            let endpoint = World::locator(0);
            let open = |link: Link<'_>, mode: Mode, zid: &str| {
                let config = config_of(link, mode, zid, None).expect("configures");
                world.open(config).expect("opens")
            };
            let listens = Link::Listens {
                endpoint: &endpoint,
                max_sessions: 1,
            };
            let listener = open(listens, Mode::Peer, "e5a1");
            world.turns_to_rest();
            assert!(!listener.is_established(), "a session alone has no node");
            assert!(nodes(&listener).is_empty());
            let client = open(
                Link::Dials(std::slice::from_ref(&endpoint)),
                Mode::Client,
                "e5a2",
            );
            world.turns_to_rest();
            assert!(listener.is_established());
            assert_eq!(nodes(&listener), BTreeSet::from(["e5a2".to_owned()]));
            assert!(client.is_established(), "the client reached the listener");
            drop(client);
            world.turns_to_rest();
            assert!(!listener.is_established(), "the client closed");
        });
    }

    /// The link of a session of the document `entry`.
    fn spec_of(entry: &str) -> SessionSpec {
        let document = format!("{{ sessions: [ {entry} ] }}");
        let mut plan = crate::sessions::read_sessions_document(&document).expect("reads");
        plan.sessions.remove(0)
    }

    /// A group is listened on at the interval and the lease the document states, under the batch
    /// the tokio run's group has, and dials nobody; its policy denies the key on every plane both
    /// ways, and governs the group where the document says so alone. Turned red by a key of the
    /// group left to its default, a rule that leaves a plane or a flow out, or the group governed
    /// by a document that does not ask it.
    #[test]
    fn a_group_is_joined_as_its_entry_states() {
        let joined = |access: &str| {
            let spec = spec_of(&format!(
                r#"{{ name: "g", mode: "peer", transport: "multicast",
                     group: {{ endpoint: "udp/224.0.0.224:7446", join_interval_ms: 100,
                               lease_ms: 2000 }}{access} }}"#
            ));
            config_of(Link::of(&spec), spec.mode, "b2", None).expect("configures")
        };
        let plain = joined("");
        for (key, value) in [
            ("mode", r#""peer""#),
            ("listen/endpoints", r#"["udp/224.0.0.224:7446"]"#),
            ("connect/endpoints", "[]"),
            ("transport/multicast/join_interval", "100"),
            ("transport/link/tx/lease", "2000"),
            ("transport/link/tx/batch_size", "2048"),
            ("access_control/enabled", "false"),
        ] {
            assert_eq!(read(&plain, key), value, "{key}");
        }
        let governs = |config: &Config| config.get_json("zext/policies/govern-multicast").ok();
        for (access, governed) in [
            (r#", access: { acl_deny: "admin/**" }"#, None),
            (
                r#", access: { acl_deny: "admin/**", govern_multicast: true }"#,
                Some(r#""on""#.to_owned()),
            ),
        ] {
            let held = joined(access);
            assert_eq!(read(&held, "access_control/enabled"), "true");
            assert_eq!(
                read(&held, "access_control/default_permission"),
                r#""allow""#
            );
            let rules = read(&held, "access_control/rules");
            for word in [
                r#""admin/**""#,
                r#""deny""#,
                r#""ingress""#,
                r#""egress""#,
                r#""put""#,
                r#""delete""#,
                r#""declare_subscriber""#,
                r#""query""#,
                r#""declare_queryable""#,
                r#""reply""#,
                r#""liveliness_token""#,
                r#""declare_liveliness_subscriber""#,
                r#""liveliness_query""#,
            ] {
                assert!(rules.contains(word), "{word} of {rules}");
            }
            assert_eq!(governs(&held), governed, "{access}");
        }
    }

    /// A session says of the nodes it reaches what the tokio run says: a group's members arrive and
    /// are lost, a listener's sessions are accepted and end, and a session that dialled says
    /// nothing until its end. Turned red by one kind's words said for another, a node that stayed
    /// said again, or one that left passed over.
    #[test]
    fn a_node_that_arrives_and_one_that_leaves_are_said_in_the_links_words() {
        let set = |zids: &[&str]| zids.iter().map(|zid| (*zid).to_owned()).collect();
        let (known, now): (BTreeSet<String>, BTreeSet<String>) =
            (set(&["a1", "b2"]), set(&["b2", "c3"]));
        assert_eq!(
            Reach::Joins.change_lines(&known, &now),
            ["peer arrived c3", "peer lost a1 (it is gone)"]
        );
        assert_eq!(
            Reach::Accepts.change_lines(&known, &now),
            ["accepted c3", "accepted a1 ended (it is gone)"]
        );
        assert!(Reach::Dials.change_lines(&known, &now).is_empty());
        assert!(Reach::Joins.change_lines(&now, &now).is_empty());
    }

    /// Each kind of entry is the link of its kind, with what the entry states of it. Turned red by
    /// an entry read into another's link, or its limit or its policy left out.
    #[test]
    fn an_entry_reads_into_the_link_of_its_kind() {
        let listen = spec_of(
            r#"{ name: "l", mode: "peer", transport: "unicast",
                 listen: { endpoints: ["tcp/127.0.0.1:7447"] }, accept: { max_sessions: 2 } }"#,
        );
        assert!(matches!(
            Link::of(&listen),
            Link::Listens {
                endpoint: "tcp/127.0.0.1:7447",
                max_sessions: 2
            }
        ));
        assert_eq!(Link::of(&listen).reach(), Reach::Accepts);
        let dial = spec_of(
            r#"{ name: "d", mode: "client", transport: "unicast",
                 connect: { endpoints: ["tcp/127.0.0.1:7447"] } }"#,
        );
        assert_eq!(Link::of(&dial).reach(), Reach::Dials);
        let group = spec_of(
            r#"{ name: "g", mode: "peer", transport: "multicast",
                 group: { endpoint: "udp/224.0.0.224:7446" }, access: { acl_deny: "a/**" } }"#,
        );
        assert_eq!(Link::of(&group).reach(), Reach::Joins);
        assert!(matches!(
            Link::of(&group),
            Link::Joins {
                access: Some(AccessSpec { acl_deny, .. }),
                ..
            } if acl_deny == "a/**"
        ));
    }
}

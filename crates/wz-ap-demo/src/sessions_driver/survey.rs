// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The survey the `scout` role asks of its session's engine (`DriverSession::survey`): a Scout
//! to a scouting group for the roles it names, and each Hello that comes back while the window is
//! open. The tokio engine asks by its own scouting window, once, on a socket for each interface
//! that carries multicast; the cooperative one by the zenoh API's `scout`, which asks again until
//! it is dropped, as upstream's does.

use crate::args::ScoutSocketArgs;

/// What a survey asks.
pub(crate) struct SurveyAsk {
    /// The roles it asks for, the Scout's `what` mask (router 0b001, peer 0b010, client 0b100).
    pub(crate) what: u8,
    /// The group, and the interface and the hop limit the Scout leaves by.
    pub(crate) socket: ScoutSocketArgs,
    /// How long the window stays open.
    pub(crate) timeout_ms: u64,
}

/// How a survey's window ended.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Surveyed {
    /// Its time passed.
    Closed,
    /// The socket it asked by was lost first, for the reason given.
    Lost(String),
}

/// A Hello as the role says it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Heard {
    /// The node's zid in zenoh's printed form.
    pub(crate) zid: String,
    /// Its role, `unknown` for bits no role maps to.
    pub(crate) whatami: &'static str,
    /// The locators it advertised, in the order it named them.
    pub(crate) locators: Vec<String>,
}

impl Heard {
    /// The role's line for it: its locators joined by `;`, `none` when it advertised none.
    pub(crate) fn line(&self) -> String {
        let locators = if self.locators.is_empty() {
            "none".to_string()
        } else {
            self.locators.join(";")
        };
        format!(
            "hello zid={} whatami={} locators={locators}",
            self.zid, self.whatami
        )
    }
}

pub(crate) use tokio_window::on_tokio;

/// The tokio engine's survey: its scouting window over the runtime's UDP drivers.
mod tokio_window {
    use std::net::{IpAddr, SocketAddr};

    use wz::runtime_tokio::link_interfaces::{
        first_ipv4_of_interface_named, scouting_interface_addresses,
    };
    use wz::runtime_tokio::runtime_impl::TokioTime;
    use wz::runtime_tokio::scouting_fanout::{
        asks_on_the_wildcard, bind_scout_sockets, scout_interface_addresses, ScoutFanOut,
    };
    use wz::runtime_tokio::scouting_glue::{
        drive_window, HelloList, HelloRecord, ScoutOutcome, ScoutParams, ScoutWindow, ScoutedHello,
    };
    use wz::runtime_tokio::session_glue::SessionZid;
    use wz::runtime_tokio::{LinkDriver, UdpDriver};

    use super::{Heard, SurveyAsk, Surveyed};
    use crate::args::ScoutSocketArgs;

    /// How often the window's new Hellos are looked for while it runs. It also paces the window's
    /// own deadline check, so it bounds how late its end can be.
    const TICK_MS: u64 = 50;

    /// The survey of `ask` by a session of zid `zid`.
    pub(crate) async fn on_tokio(
        zid: SessionZid,
        ask: &SurveyAsk,
        on_started: impl FnOnce(),
        on_hello: impl FnMut(Heard),
    ) -> Result<Surveyed, String> {
        let mut driver = bind_window(ask.socket.socket(), &ask.socket).await?;
        Ok(ask_over(&mut driver, zid, ask, on_started, on_hello).await)
    }

    /// The window of `ask` over `driver`, the sockets it asks by.
    async fn ask_over(
        driver: &mut impl LinkDriver,
        zid: SessionZid,
        ask: &SurveyAsk,
        on_started: impl FnOnce(),
        on_hello: impl FnMut(Heard),
    ) -> Surveyed {
        let mut window = ScoutWindow::new(ScoutParams {
            what: ask.what,
            zid: Some(zid),
            timeout_ms: ask.timeout_ms,
            // The survey arm: every node of the window is reported, not the first.
            exit_on_first: false,
        });
        let clock = TokioTime::new();
        on_started();
        let mut record = Reporting {
            hellos: HelloList::new(),
            on_hello,
            said: 0,
        };
        let outcome = drive_window(driver, &mut window, &mut record, &clock, None, TICK_MS).await;
        match outcome {
            Some(ScoutOutcome::LinkLost(cause)) => Surveyed::Lost(format!("{cause:?}")),
            _ => Surveyed::Closed,
        }
    }

    /// The addresses a window asks by, each an ask socket pinned to it, and whether it asks on
    /// the family wildcard as well. A document that names `interface` asks by each address it
    /// names (`lookup` reading a name) and never by the wildcard, as zenoh's scout binds one
    /// socket for each interface its config names (`zenoh/src/api/scouting.rs` @
    /// `.filter_map(|iface| Runtime::bind_ucast_port(iface, multicast_ttl).ok())`): an unpinned
    /// socket leaves by the kernel's choice of interface, where a node heard on the named one
    /// alone never hears the Scout. One that names none asks by what `walk` finds, and by the
    /// wildcard where the walk could not be made or found nothing and `wildcard_ask`
    /// ([`asks_on_the_wildcard`]).
    fn asked_by(
        interface: Option<&str>,
        lookup: impl Fn(&str) -> Option<IpAddr>,
        walk: impl FnOnce() -> Option<Vec<IpAddr>>,
        wildcard_ask: bool,
    ) -> (Vec<IpAddr>, bool) {
        match interface {
            Some(text) => (scouting_interface_addresses(text, lookup), false),
            None => {
                let walked = walk();
                let wildcard = asks_on_the_wildcard(walked.as_deref(), wildcard_ask);
                (walked.unwrap_or_default(), wildcard)
            }
        }
    }

    /// The sockets of one window: the Scout leaves by every multicast-capable interface, or by
    /// each the document names, and each Hello comes back to the socket its Scout left from, as
    /// in zenoh (one unicast socket per interface) and in the survey of the C ABI ([`asked_by`]).
    ///
    /// A window left with no ask socket asks on one pinned as the document says. That socket is
    /// never the group socket: a Hello is unicast to the asker's source port, and a source port
    /// shared with another scouting node on the host (the responder binds the group port too)
    /// would hand the Hello to whichever socket the kernel picks. The group socket only listens.
    async fn bind_window(
        group: SocketAddr,
        socket: &ScoutSocketArgs,
    ) -> Result<ScoutFanOut, String> {
        let (group_ip, port) = (group.ip(), group.port());
        // The snapshot of a sessions document's node, which has no `zext` member: every socket of
        // the window is opened under it.
        let policy = crate::args::resolve_policy();
        let (locals, wildcard) = asked_by(
            socket.interface.as_deref(),
            first_ipv4_of_interface_named,
            scout_interface_addresses,
            policy.scout_wildcard_ask(),
        );
        let (mut ask, refused) =
            bind_scout_sockets(group_ip, port, &locals, socket.ttl, &policy, wildcard).await;
        if ask.is_empty() {
            let one =
                UdpDriver::bind_multicast_tx(group_ip, port, socket.as_socket_config(&policy))
                    .await
                    .map_err(|e| format!("could not open a scouting socket: {e}"))?;
            ask.push(one);
        }
        let listening =
            UdpDriver::bind_scouting_group(group_ip, port, socket.as_socket_config(&policy))
                .await
                .ok();
        ScoutFanOut::over_optional(listening, ask, refused)
            .map(|(driver, _shape)| driver)
            .ok_or_else(|| "no socket to scout with".to_string())
    }

    /// One Hello as the role says it.
    fn heard_of(hello: &ScoutedHello) -> Heard {
        Heard {
            zid: wz::runtime_tokio::zid_hex::zid_to_zenoh_hex(&hello.zid),
            whatami: hello.whatami.to_str(),
            locators: hello.locators.clone(),
        }
    }

    /// The record of the window: every Hello it takes, each handed on as the window takes it, so
    /// a harness waiting on a line sees each Hello when it came and not at the window's end.
    struct Reporting<F: FnMut(Heard)> {
        hellos: HelloList,
        on_hello: F,
        said: usize,
    }

    impl<F: FnMut(Heard)> HelloRecord for Reporting<F> {
        fn stage(&mut self, bytes: &[u8], exit_on_first: bool) -> bool {
            self.hellos.stage(bytes, exit_on_first)
        }

        fn commit(&mut self) {
            self.hellos.commit();
            for hello in self.hellos.hellos().iter().skip(self.said) {
                (self.on_hello)(heard_of(hello));
                self.said += 1;
            }
        }
    }

    #[cfg(test)]
    mod tests {
        use std::cell::RefCell;
        use std::io;
        use std::time::Duration;

        use wz::runtime_tokio::{LinkEvent, LostCause, Reliability, RxFrame, TxFrame};

        use super::*;

        /// A document that names `interface` asks by each address it names, a name read by the
        /// lookup and one that finds nothing left out, and never by the unpinned wildcard,
        /// whatever the walk would find and whatever the wildcard policy says: the Scout leaves by
        /// the named interface, where a node heard on it alone answers. The CONTROL is a document
        /// that names none, which asks by what the walk found, and by the wildcard where the
        /// build cannot walk. Turned red by a named interface read as a walk the build could not
        /// make (`asks_on_the_wildcard(None, _)`), which binds one socket the kernel routes.
        #[test]
        fn a_named_interface_asks_by_its_addresses_and_never_by_the_wildcard() {
            let lo = IpAddr::from([127, 0, 0, 1]);
            let eth = IpAddr::from([192, 0, 2, 7]);
            let lookup = |name: &str| (name == "eth9").then_some(eth);
            let walk_finds_eth = || Some(vec![eth]);
            for wildcard_ask in [false, true] {
                assert_eq!(
                    asked_by(Some("127.0.0.1"), lookup, walk_finds_eth, wildcard_ask),
                    (vec![lo], false),
                    "an address literal, policy {wildcard_ask}"
                );
                assert_eq!(
                    asked_by(Some("127.0.0.1, eth9"), lookup, || None, wildcard_ask),
                    (vec![lo, eth], false),
                    "a list, a name read by the lookup, policy {wildcard_ask}"
                );
                assert_eq!(
                    asked_by(Some("no-such-interface"), lookup, || None, wildcard_ask),
                    (Vec::new(), false),
                    "a name that finds nothing asks by nothing, policy {wildcard_ask}"
                );
            }
            assert_eq!(
                asked_by(None, lookup, walk_finds_eth, false),
                (vec![eth], false),
                "CONTROL: none named asks by the walk"
            );
            assert_eq!(
                asked_by(None, lookup, || None, false),
                (Vec::new(), true),
                "CONTROL: a build that cannot walk asks by the wildcard"
            );
        }

        /// A Hello says its zid in zenoh's printed form, its role, and its locators joined by `;`,
        /// `none` when it advertised none.
        #[test]
        fn a_hello_is_one_line() {
            let hello = ScoutedHello {
                version: 9,
                whatami: wz::runtime_tokio::session_glue::WhatAmI::Peer,
                zid: [0x01, 0xdd].into(),
                locators: vec!["tcp/192.0.2.1:7447".into(), "udp/192.0.2.1:7447".into()],
            };
            assert_eq!(
                heard_of(&hello).line(),
                "hello zid=dd01 whatami=peer locators=tcp/192.0.2.1:7447;udp/192.0.2.1:7447"
            );
            let bare = ScoutedHello {
                locators: Vec::new(),
                ..hello
            };
            assert_eq!(
                heard_of(&bare).line(),
                "hello zid=dd01 whatami=peer locators=none"
            );
        }

        /// Each Hello is handed on once, when the window takes it, and not when it is only
        /// staged. Turned red by a record that hands a Hello on twice, or before the window took
        /// it.
        #[test]
        fn each_hello_is_handed_on_once_as_the_window_takes_it() {
            let mut heard = Vec::new();
            let mut record = Reporting {
                hellos: HelloList::new(),
                on_hello: |hello: Heard| heard.push(hello.zid),
                said: 0,
            };
            // [S_MID_HELLO][version][cbyte: peer, a zid of one byte][zid]
            assert!(record.stage(&[0x02, 0x09, 0x01, 0x11], false));
            record.commit();
            assert_eq!(record.said, 1, "handed on when it was taken");
            assert!(record.stage(&[0x02, 0x09, 0x01, 0x22], false));
            assert_eq!(record.said, 1, "a staged Hello is not handed on");
            record.commit();
            assert_eq!(record.said, 2);
            drop(record);
            assert_eq!(heard, ["11", "22"]);
        }

        /// A scouting group in memory: what was asked of it, and what it answers with.
        #[derive(Default)]
        struct Group {
            asked: Vec<Vec<u8>>,
            answers: std::collections::VecDeque<LinkEvent>,
        }

        impl LinkDriver for Group {
            async fn open(&mut self) -> io::Result<()> {
                Ok(())
            }

            async fn send(&mut self, frame: &TxFrame<'_>, _: Reliability) -> io::Result<()> {
                self.asked.push(frame.bytes.to_vec());
                Ok(())
            }

            async fn close(&mut self) -> io::Result<()> {
                Ok(())
            }

            /// The answers there are, and then silence.
            async fn poll_event(&mut self) -> LinkEvent {
                match self.answers.pop_front() {
                    Some(answer) => answer,
                    None => std::future::pending().await,
                }
            }
        }

        /// What the role heard of `group` in a window of three seconds, how the window ended, and
        /// how long it was open.
        async fn surveyed(group: &mut Group) -> (Vec<String>, Surveyed, Duration) {
            let ask = SurveyAsk {
                what: 0b010,
                socket: ScoutSocketArgs::default(),
                timeout_ms: 3_000,
            };
            let said = RefCell::new(Vec::new());
            let began = tokio::time::Instant::now();
            let end = ask_over(
                group,
                [0x7e].into(),
                &ask,
                || said.borrow_mut().push("started".to_owned()),
                |hello| said.borrow_mut().push(hello.line()),
            )
            .await;
            (said.into_inner(), end, began.elapsed())
        }

        /// A window asks once, for the roles named and as the session's zid, reports every node
        /// that answers rather than the first, and closes when its time has passed. Turned red by a
        /// window that ends at its first Hello, asks for other roles, or has another length.
        #[tokio::test(start_paused = true)]
        async fn a_window_reports_every_node_that_answers_until_its_time_has_passed() {
            let hello = |zid| LinkEvent::Rx(RxFrame::new(vec![0x02, 0x09, 0x01, zid]));
            let mut group = Group {
                answers: [hello(0x11), hello(0x22)].into(),
                ..Group::default()
            };
            let (said, end, open_for) = surveyed(&mut group).await;
            assert_eq!(
                said,
                [
                    "started",
                    "hello zid=11 whatami=peer locators=none",
                    "hello zid=22 whatami=peer locators=none",
                ]
            );
            assert_eq!(end, Surveyed::Closed);
            assert_eq!(open_for, Duration::from_millis(3_000));
            // [S_MID_SCOUT][version][cbyte: what, a zid of one byte follows][zid]
            assert_eq!(group.asked, [[0x01, 0x09, 0b010 | 0x08, 0x7e]]);
        }

        /// A window whose link is lost ends then, and says why.
        #[tokio::test(start_paused = true)]
        async fn a_window_whose_link_is_lost_ends_with_the_reason() {
            let mut group = Group {
                answers: [LinkEvent::Lost {
                    cause: LostCause::OsError(0),
                }]
                .into(),
                ..Group::default()
            };
            let (said, end, open_for) = surveyed(&mut group).await;
            assert_eq!(said, ["started"]);
            assert_eq!(end, Surveyed::Lost("OsError(0)".to_owned()));
            assert_eq!(open_for, Duration::ZERO);
        }
    }
}

#[cfg(feature = "engine-coop")]
pub(crate) use coop_scout::on_coop;

/// The cooperative engine's survey: the zenoh API's `scout`, on the group, the interface and the
/// hop limit its configuration states.
#[cfg(feature = "engine-coop")]
mod coop_scout {
    use std::time::Duration;

    use wz::zenoh_family::zenoh::config::WhatAmIMatcher;
    use wz::zenoh_family::zenoh::scouting::Hello;
    use wz::zenoh_family::zenoh::{self, Config, Wait};

    use super::{Heard, SurveyAsk, Surveyed};
    use crate::coop_demo::json_text;

    /// The survey of `ask`: the scout runs until the window's time passes and is dropped then.
    pub(crate) async fn on_coop(
        ask: &SurveyAsk,
        on_started: impl FnOnce(),
        on_hello: impl Fn(Heard) + Send + Sync + 'static,
    ) -> Result<Surveyed, String> {
        let scout = zenoh::scout(matcher_of(ask.what), config_of(ask)?)
            .callback(move |hello| on_hello(heard_of(&hello)))
            .wait()
            .map_err(|e| e.to_string())?;
        on_started();
        tokio::time::sleep(Duration::from_millis(ask.timeout_ms)).await;
        scout.stop();
        Ok(Surveyed::Closed)
    }

    /// The roles of a `what` mask as the API takes them.
    pub(super) fn matcher_of(what: u8) -> WhatAmIMatcher {
        let mut matcher = WhatAmIMatcher::empty();
        if what & 0b001 != 0 {
            matcher = matcher.router();
        }
        if what & 0b010 != 0 {
            matcher = matcher.peer();
        }
        if what & 0b100 != 0 {
            matcher = matcher.client();
        }
        matcher
    }

    /// The configuration the scout reads: the group always, which the tokio window resolves to
    /// zenoh's default when none is named, and the interface and the hop limit where named.
    pub(super) fn config_of(ask: &SurveyAsk) -> Result<Config, String> {
        let mut members = vec![(
            "scouting/multicast/address",
            json_text(&ask.socket.socket().to_string()),
        )];
        if let Some(interface) = &ask.socket.interface {
            members.push(("scouting/multicast/interface", json_text(interface)));
        }
        if let Some(ttl) = ask.socket.ttl {
            members.push(("scouting/multicast/ttl", ttl.to_string()));
        }
        let mut config = Config::default();
        for (key, value) in members {
            config
                .insert_json5(key, &value)
                .map_err(|e| format!("{key} = {value}: {e}"))?;
        }
        Ok(config)
    }

    fn heard_of(hello: &Hello) -> Heard {
        Heard {
            zid: hello.zid().to_string(),
            whatami: hello.whatami().to_str(),
            locators: hello.locators().iter().map(ToString::to_string).collect(),
        }
    }

    #[cfg(test)]
    mod tests {
        use super::*;
        use crate::args::ScoutSocketArgs;

        /// Each role bit asks for its role and no other. Turned red by a bit read as another
        /// role, which the mask's order in the role table and the API's share.
        #[test]
        fn each_role_bit_asks_for_its_role() {
            assert_eq!(matcher_of(0b001), WhatAmIMatcher::empty().router());
            assert_eq!(matcher_of(0b010), WhatAmIMatcher::empty().peer());
            assert_eq!(matcher_of(0b100), WhatAmIMatcher::empty().client());
            assert_eq!(matcher_of(0b011), WhatAmIMatcher::empty().router().peer());
        }

        /// The scout reads the group, the interface and the hop limit the role names, and
        /// zenoh's default group when it names none, as the tokio window asks on it. Turned red
        /// by a key left out.
        #[test]
        fn the_scout_reads_the_group_the_role_names() {
            let read = |config: &Config, key: &str| config.get_json(key).expect("a key");
            let named = config_of(&SurveyAsk {
                what: 0b010,
                socket: ScoutSocketArgs {
                    address: Some("224.0.0.99:7000".parse().expect("a socket")),
                    interface: Some("lo".to_owned()),
                    ttl: Some(3),
                },
                timeout_ms: 10,
            })
            .expect("configures");
            assert_eq!(
                read(&named, "scouting/multicast/address"),
                r#""224.0.0.99:7000""#
            );
            assert_eq!(read(&named, "scouting/multicast/interface"), r#""lo""#);
            assert_eq!(read(&named, "scouting/multicast/ttl"), "3");
            let unnamed = config_of(&SurveyAsk {
                what: 0b010,
                socket: ScoutSocketArgs::default(),
                timeout_ms: 10,
            })
            .expect("configures");
            assert_eq!(
                read(&unnamed, "scouting/multicast/address"),
                r#""224.0.0.224:7446""#,
                "zenoh's default group, which a configuration that names none leaves unset"
            );
        }
    }
}

// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! What the lower tester's adapter could not carry out, as values.
//!
//! A test system tells its own failures from the implementation's: a link it could not open, an
//! upper tester it could not reach and a tap that refused what it was told are no conduct of the
//! implementation. A fault says which of them happened and why, and which failure of the test
//! system it is to the run, if it is one ([`Fault::failure`]).

use std::fmt;
use std::io;
use std::net::SocketAddr;
use std::time::Duration;

use sce_rust_runtime::test::{AdapterFailure, TestSystemFailure};

use crate::pixit::Group;
use crate::stream_link::{Closed, WriteRefused};

/// An error the host gave, as a value that can be kept and compared.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HostError {
    /// The error's kind.
    pub kind: io::ErrorKind,
    /// The error in the host's words.
    pub text: String,
}

impl From<io::Error> for HostError {
    fn from(error: io::Error) -> Self {
        HostError {
            kind: error.kind(),
            text: error.to_string(),
        }
    }
}

impl fmt::Display for HostError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.text)
    }
}

/// One thing the adapter could not carry out.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Fault {
    /// A connection of the test system could not be made.
    Unopened(Unopened),
    /// A message the run sent on the system port `port` was not carried.
    Unsent {
        /// The system port.
        port: String,
        /// Why.
        why: Unsent,
    },
    /// The connection of the system port `port` ended, and no port of the run reports it.
    Ended {
        /// The system port.
        port: String,
        /// How.
        how: Ended,
    },
    /// The tap refused octets of the system port `port`, so what it kept of the link is not
    /// whole.
    Untapped {
        /// The system port.
        port: String,
        /// The tap's error.
        error: HostError,
    },
}

impl Fault {
    /// The failure of the test system this is, as the run is told it; none for what the
    /// implementation did to its test link, which the test case judges.
    ///
    /// `is_upper` says the fault's port is the upper tester's channel, and `has_ended` that the
    /// run is over: an upper tester that leaves then has done its part.
    pub fn failure(&self, is_upper: bool, has_ended: bool) -> Option<TestSystemFailure> {
        let (class, port, why) = match self {
            Fault::Unopened(unopened) => return Some(unopened.failure()),
            Fault::Untapped { port, .. } => (AdapterFailure::RecorderFailed, port, self.why()),
            Fault::Ended { port, how } => {
                let class = match how {
                    // What the link brought and the run was not handed may be what the test case
                    // then waited for.
                    Ended::Overrun { .. } => AdapterFailure::ObservationIncomplete,
                    Ended::Overlong { .. } if is_upper => AdapterFailure::ObservationIncomplete,
                    Ended::Overlong { .. } => AdapterFailure::AdapterFailed,
                    Ended::Unread(_) if !is_upper => AdapterFailure::ObservationIncomplete,
                    Ended::Closed(_) | Ended::Unread(_) if is_upper && !has_ended => {
                        AdapterFailure::UpperTesterLost
                    }
                    Ended::Closed(_) | Ended::Unread(_) => return None,
                };
                (class, port, self.why())
            }
            Fault::Unsent { port, why } => {
                let class = match why {
                    // A test case sends on a link the implementation dials once something has
                    // arrived on it, so it is the test system that had no link for the send.
                    Unsent::BeforeDial if !is_upper => AdapterFailure::AdapterFailed,
                    Unsent::NotHeld
                    | Unsent::Value(_)
                    | Unsent::Octets(_)
                    | Unsent::Unknown(_)
                    | Unsent::GroupHeld
                    | Unsent::AfterOwnEnd
                    | Unsent::GroupEnded
                    | Unsent::Joining
                    | Unsent::JoinOfOne
                    | Unsent::GroupJoined
                    | Unsent::Refused(
                        WriteRefused::FirstWriteEmpty
                        | WriteRefused::SecondWriteEmpty { .. }
                        | WriteRefused::Overlong { .. }
                        | WriteRefused::Datagram,
                    ) => AdapterFailure::AdapterFailed,
                    // Nobody but the host is asked for a datagram to a group.
                    Unsent::Refused(WriteRefused::Ungrouped(_)) => {
                        AdapterFailure::TestLinkUnavailable
                    }
                    Unsent::BeforeDial
                    | Unsent::AfterClose
                    | Unsent::AfterFailure
                    | Unsent::Refused(WriteRefused::Cancelled | WriteRefused::Io(_)) => {
                        if !is_upper {
                            return None;
                        }
                        AdapterFailure::UpperTesterLost
                    }
                };
                (class, port, self.why())
            }
        };
        Some(TestSystemFailure::new(class, why).on(port))
    }

    /// Why it happened, without the system port it is of.
    fn why(&self) -> String {
        match self {
            Fault::Unopened(unopened) => unopened.why.to_string(),
            Fault::Unsent { why, .. } => why.to_string(),
            Fault::Ended { how, .. } => how.to_string(),
            Fault::Untapped { error, .. } => format!("the tap refused its octets: {error}"),
        }
    }
}

/// A connection of the test system that could not be made.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Unopened {
    /// Whose connection.
    pub what: Opening,
    /// Why.
    pub why: Unmade,
}

impl Unopened {
    /// The failure of the test system it is.
    pub fn failure(&self) -> TestSystemFailure {
        let why = self.why.to_string();
        match &self.what {
            Opening::UpperTester => {
                TestSystemFailure::new(AdapterFailure::UpperTesterUnreachable, why)
            }
            Opening::Link(port) => {
                TestSystemFailure::new(AdapterFailure::TestLinkUnavailable, why).on(port)
            }
        }
    }
}

/// A connection the test system makes.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Opening {
    /// The channel to the upper tester.
    UpperTester,
    /// The test link on this system port.
    Link(String),
}

/// Why a connection could not be made.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Unmade {
    /// The adapter already holds the system port `port`.
    Held {
        /// The system port, the link's own or its adapter control port.
        port: String,
    },
    /// The test environment places the link nowhere: its locator is not stated, or not read.
    Unplaced(String),
    /// The host refused a listener at `at`.
    Unbound {
        /// The lower tester's address.
        at: SocketAddr,
        /// The host's error.
        error: HostError,
    },
    /// The host made the lower tester no member of a multicast group.
    Unjoined {
        /// The group.
        group: Group,
        /// The host's error.
        error: HostError,
    },
    /// The dial was refused.
    Undialled {
        /// The address dialled.
        to: SocketAddr,
        /// The source address, if one was given.
        from: Option<SocketAddr>,
        /// The host's error.
        error: HostError,
    },
    /// The dial was not answered within `within` of the adapter's clock.
    Unanswered {
        /// The address dialled.
        to: SocketAddr,
        /// The time it was given.
        within: Duration,
    },
    /// The run was cancelled while the dial waited.
    Cancelled {
        /// The address dialled.
        to: SocketAddr,
    },
    /// The host failed the wait for the implementation's dial.
    Unaccepted(HostError),
    /// The connection was made, and the host refused what a link needs of it.
    Unusable(HostError),
}

/// Why a message was not carried.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Unsent {
    /// The adapter does not hold the system port.
    NotHeld,
    /// The system port carries octets, and a value of this type was sent on it.
    Value(String),
    /// The system port carries values, and octets of this type were sent on it.
    Octets(String),
    /// The adapter carries out no message of this type.
    Unknown(String),
    /// The implementation has not dialled yet.
    BeforeDial,
    /// The implementation ended the link.
    AfterClose,
    /// The link failed before: it could not be opened, or was read past its bound.
    AfterFailure,
    /// The link refused the write.
    Refused(WriteRefused),
    /// The link is a multicast group's, whose reading is not held: the host drops a datagram it has
    /// no room for, and nobody who sent it waits.
    GroupHeld,
    /// The lower tester ended the link itself, as the run had asked.
    AfterOwnEnd,
    /// The link is a multicast group's, which no member ends.
    GroupEnded,
    /// Messages were sent to leave as one write, which the last of them did not come for.
    Joining,
    /// A join asked for no message after the next one.
    JoinOfOne,
    /// The link is a multicast group's, where a message is a datagram.
    GroupJoined,
}

/// How a connection ended.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Ended {
    /// The other end closed it.
    Closed(Closed),
    /// It carried a frame of `length` octets, past the channel's bound.
    Overlong {
        /// The stated length.
        length: u32,
    },
    /// The other end sent more than a run is handed of a link.
    Overrun {
        /// The most octets a run is handed.
        most: usize,
    },
    /// The host failed a read of it, and it reads nothing more.
    Unread(HostError),
}

impl fmt::Display for Fault {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Fault::Unopened(unopened) => unopened.fmt(f),
            Fault::Unsent { port, .. }
            | Fault::Ended { port, .. }
            | Fault::Untapped { port, .. } => write!(f, "system port {port}: {}", self.why()),
        }
    }
}

impl fmt::Display for Unopened {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match &self.what {
            Opening::UpperTester => write!(f, "the upper tester: {}", self.why),
            Opening::Link(port) => write!(f, "system port {port}: {}", self.why),
        }
    }
}

impl std::error::Error for Unopened {}

impl fmt::Display for Unmade {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Unmade::Held { port } => {
                write!(f, "the adapter already holds the system port {port}")
            }
            Unmade::Unplaced(why) => f.write_str(why),
            Unmade::Unbound { at, error } => write!(f, "listening on {at} failed: {error}"),
            Unmade::Unjoined {
                group: Group::V4 { group, interface },
                error,
            } => write!(f, "joining {group} on {interface} failed: {error}"),
            Unmade::Unjoined {
                group: Group::V6 { group, interface },
                error,
            } => write!(
                f,
                "joining {group} on interface {interface} failed: {error}"
            ),
            Unmade::Undialled {
                to,
                from: None,
                error,
            } => write!(f, "dialling {to} failed: {error}"),
            Unmade::Undialled {
                to,
                from: Some(from),
                error,
            } => write!(f, "dialling {to} from {from} failed: {error}"),
            Unmade::Unanswered { to, within } => {
                write!(f, "dialling {to} was not answered within {within:?}")
            }
            Unmade::Cancelled { to } => write!(f, "dialling {to} was cancelled"),
            Unmade::Unaccepted(error) => {
                write!(f, "waiting for the implementation's dial failed: {error}")
            }
            Unmade::Unusable(error) => write!(f, "the connection is not usable: {error}"),
        }
    }
}

impl fmt::Display for Unsent {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Unsent::NotHeld => f.write_str("a send on it, which the adapter does not hold"),
            Unsent::Value(type_name) => {
                write!(
                    f,
                    "carries octets, and a value of {type_name} was sent on it"
                )
            }
            Unsent::Octets(type_name) => {
                write!(
                    f,
                    "carries values, and octets of {type_name} were sent on it"
                )
            }
            Unsent::Unknown(type_name) => {
                write!(f, "{type_name} is no message the adapter carries out")
            }
            Unsent::BeforeDial => f.write_str("a send before the implementation dialled"),
            Unsent::AfterClose => f.write_str("a send after the implementation ended the link"),
            Unsent::AfterFailure => f.write_str("a send on a link that failed"),
            Unsent::Refused(refused) => refused.fmt(f),
            Unsent::GroupHeld => f.write_str("a hold of the reading of a multicast group"),
            Unsent::AfterOwnEnd => f.write_str("a send after the lower tester ended the link"),
            Unsent::GroupEnded => f.write_str("an end of a multicast group"),
            Unsent::Joining => f.write_str("messages still wait to leave as one write"),
            Unsent::JoinOfOne => f.write_str("a join of a message with none after it"),
            Unsent::GroupJoined => f.write_str("a join of messages to a multicast group"),
        }
    }
}

impl fmt::Display for Ended {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Ended::Closed(how) => write!(
                f,
                "the other end closed it ({how:?}), and no adapter control port reports it"
            ),
            Ended::Overlong { length } => {
                write!(f, "a frame of {length} octets, past the channel's bound")
            }
            Ended::Overrun { most } => write!(
                f,
                "the other end sent more than the {most} octets a run is handed of a link"
            ),
            Ended::Unread(error) => write!(f, "the host failed a read of it: {error}"),
        }
    }
}

#[cfg(test)]
mod tests {
    use std::net::{Ipv4Addr, SocketAddrV4, SocketAddrV6};

    use super::*;

    #[test]
    fn a_fault_names_what_failed_and_why() {
        let to = SocketAddr::from((Ipv4Addr::LOCALHOST, 7));
        let error = HostError::from(io::Error::new(io::ErrorKind::ConnectionRefused, "refused"));
        assert_eq!(error.kind, io::ErrorKind::ConnectionRefused);
        let unopened = |what: Opening, why: Unmade| Fault::Unopened(Unopened { what, why });
        for (fault, text) in [
            (
                unopened(
                    Opening::UpperTester,
                    Unmade::Undialled {
                        to,
                        from: None,
                        error: error.clone(),
                    },
                ),
                "the upper tester: dialling 127.0.0.1:7 failed: refused",
            ),
            (
                unopened(
                    Opening::Link("link".to_string()),
                    Unmade::Unanswered {
                        to,
                        within: Duration::from_secs(2),
                    },
                ),
                "system port link: dialling 127.0.0.1:7 was not answered within 2s",
            ),
            (
                unopened(
                    Opening::Link("link".to_string()),
                    Unmade::Unbound {
                        at: to,
                        error: error.clone(),
                    },
                ),
                "system port link: listening on 127.0.0.1:7 failed: refused",
            ),
            (
                unopened(
                    Opening::Link("link".to_string()),
                    Unmade::Unjoined {
                        group: Group::V4 {
                            group: SocketAddrV4::new(Ipv4Addr::new(224, 0, 0, 224), 7),
                            interface: Ipv4Addr::LOCALHOST,
                        },
                        error: error.clone(),
                    },
                ),
                "system port link: joining 224.0.0.224:7 on 127.0.0.1 failed: refused",
            ),
            (
                unopened(
                    Opening::Link("link".to_string()),
                    Unmade::Unjoined {
                        group: Group::V6 {
                            group: SocketAddrV6::new("ff02::1".parse().unwrap(), 7, 0, 0),
                            interface: 2,
                        },
                        error: error.clone(),
                    },
                ),
                "system port link: joining [ff02::1]:7 on interface 2 failed: refused",
            ),
            (
                Fault::Ended {
                    port: "link".to_string(),
                    how: Ended::Unread(error.clone()),
                },
                "system port link: the host failed a read of it: refused",
            ),
            (
                Fault::Ended {
                    port: "link".to_string(),
                    how: Ended::Overrun { most: 5 },
                },
                "system port link: the other end sent more than the 5 octets a run is handed of a link",
            ),
            (
                Fault::Untapped {
                    port: "link".to_string(),
                    error,
                },
                "system port link: the tap refused its octets: refused",
            ),
        ] {
            assert_eq!(fault.to_string(), text);
        }
    }

    #[test]
    fn what_the_implementation_does_to_the_test_link_is_no_failure_of_the_test_system() {
        use AdapterFailure as Is;
        let on = |port: &str, why: Unsent| Fault::Unsent {
            port: port.to_string(),
            why,
        };
        let ended = |port: &str, how: Ended| Fault::Ended {
            port: port.to_string(),
            how,
        };
        let host = || HostError::from(io::Error::from(io::ErrorKind::BrokenPipe));
        let refused = || Unsent::Refused(WriteRefused::Io(host()));
        let closed = || Ended::Closed(Closed::Reset);
        let suite = Some(Is::AdapterFailed);
        for (fault, has_ended, expected) in [
            (on("link", refused()), false, None),
            (on("link", Unsent::BeforeDial), false, suite),
            (
                on("ut", Unsent::BeforeDial),
                true,
                Some(Is::UpperTesterLost),
            ),
            (on("link", Unsent::AfterClose), false, None),
            (on("link", Unsent::AfterFailure), false, None),
            (ended("link", closed()), false, None),
            (on("ut", refused()), true, Some(Is::UpperTesterLost)),
            (
                on("ut", Unsent::AfterClose),
                true,
                Some(Is::UpperTesterLost),
            ),
            (ended("ut", closed()), false, Some(Is::UpperTesterLost)),
            (ended("ut", closed()), true, None),
            (on("ac", Unsent::Unknown("X".into())), false, suite),
            (on("ac", Unsent::GroupHeld), false, suite),
            (on("ac", Unsent::GroupEnded), false, suite),
            (on("link", Unsent::Joining), true, suite),
            (on("ac", Unsent::JoinOfOne), false, suite),
            (on("link", Unsent::GroupJoined), false, suite),
            (on("link", Unsent::AfterOwnEnd), false, suite),
            (on("x", Unsent::NotHeld), false, suite),
            (
                ended("link", Ended::Unread(host())),
                false,
                Some(Is::ObservationIncomplete),
            ),
            (
                ended("link", Ended::Overrun { most: 1 }),
                true,
                Some(Is::ObservationIncomplete),
            ),
            (ended("link", Ended::Overlong { length: 1 }), true, suite),
            (
                ended("ut", Ended::Overrun { most: 1 }),
                true,
                Some(Is::ObservationIncomplete),
            ),
            (
                ended("ut", Ended::Overlong { length: 1 }),
                true,
                Some(Is::ObservationIncomplete),
            ),
            (
                ended("ut", Ended::Unread(host())),
                false,
                Some(Is::UpperTesterLost),
            ),
            (ended("ut", Ended::Unread(host())), true, None),
            (
                on("link", Unsent::Refused(WriteRefused::Ungrouped(host()))),
                false,
                Some(Is::TestLinkUnavailable),
            ),
            (
                on("link", Unsent::Refused(WriteRefused::Datagram)),
                false,
                suite,
            ),
            (
                on("link", Unsent::Refused(WriteRefused::FirstWriteEmpty)),
                false,
                suite,
            ),
            (
                Fault::Untapped {
                    port: "ut".to_string(),
                    error: host(),
                },
                true,
                Some(Is::RecorderFailed),
            ),
        ] {
            let (Fault::Unsent { port, .. }
            | Fault::Ended { port, .. }
            | Fault::Untapped { port, .. }) = &fault
            else {
                panic!("{fault:?} is of no port");
            };
            let failure = fault.failure(port == "ut", has_ended);
            let class = failure.as_ref().map(|failure| failure.class);
            assert_eq!(class, expected, "{fault:?}");
            if let Some(failure) = failure {
                assert_eq!(failure.system_port.as_ref(), Some(port));
                assert_eq!(
                    fault.to_string(),
                    format!("system port {port}: {}", failure.detail)
                );
            }
        }
    }

    #[test]
    fn a_connection_that_was_not_made_is_a_failure_of_what_it_was_to() {
        let why = || Unmade::Unplaced("nowhere".to_string());
        for (what, said) in [
            (Opening::UpperTester, "upper-tester-unreachable: nowhere"),
            (
                Opening::Link("link".to_string()),
                "test-link-unavailable: system port 'link': nowhere",
            ),
        ] {
            let unopened = Unopened { what, why: why() };
            assert_eq!(unopened.failure().to_string(), said);
            let fault = Fault::Unopened(unopened.clone());
            assert_eq!(fault.failure(false, true), Some(unopened.failure()));
        }
    }
}

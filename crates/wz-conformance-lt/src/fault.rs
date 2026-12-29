// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! What the lower tester's adapter could not carry out, as values.
//!
//! A test system tells its own failures from the implementation's: a link it could not open, an
//! upper tester it could not reach and a tap that refused what it was told are no conduct of the
//! implementation. A fault says which of them happened and why; what follows from it is the
//! caller's.

use std::fmt;
use std::io;
use std::net::SocketAddr;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use crate::pixit::Group;
use crate::stream_link::{Closed, WriteRefused};

/// What the adapter could not carry out, in the order it happened.
pub type Faults = Arc<Mutex<Vec<Fault>>>;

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

/// A connection of the test system that could not be made.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Unopened {
    /// Whose connection.
    pub what: Opening,
    /// Why.
    pub why: Unmade,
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
            Fault::Unsent { port, why } => write!(f, "system port {port}: {why}"),
            Fault::Ended { port, how } => write!(f, "system port {port}: {how}"),
            Fault::Untapped { port, error } => {
                write!(f, "system port {port}: the tap refused its octets: {error}")
            }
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
}

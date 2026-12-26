// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! What an upper tester of the conformance suite answers to every service primitive, one row a
//! request: done, or refused with the reason it names, as `conformance/suite/upper-testers.toml`
//! states of it. A primitive that is done is held to what a
//! node on the other end of the session saw of it, or to what the upper tester said it saw of that
//! node.
//!
//! The test speaks the test management protocol to the program itself, so what is judged is the
//! upper tester and nothing of the lower one. The program is given its listening socket as its
//! standard input, so no port is picked, and it is dialled before it runs. The node on the other end
//! is a session of this process on a port the kernel chose, of the `zenoh` the including package
//! depends on: `conformance/ut-zenoh` includes this file too, and its node is upstream's.
//!
//! What a session has said and what it was told have one order on their link: a get answered by that
//! node ends after everything either end said before it, and stands wherever a request must have
//! reached the other end before the next.

use std::collections::VecDeque;
use std::io::ErrorKind;
use std::net::{Ipv4Addr, SocketAddr, TcpListener, TcpStream, UdpSocket};
use std::os::fd::OwnedFd;
use std::path::Path;
use std::process::{Child, Command, Stdio};
use std::time::Duration;

use sce_forge_runtime::codec::SceCursor;
use sce_forge_runtime::portable::{Heap, SceString};
use wz_conformance_suite::upper::{UpperTester as Tester, UpperTesterFile};
use wz_conformance_ut::executor::{text, Bytes, Confirm, Lower, Text, Upper, TMP_VERSION};
use wz_conformance_ut::tmp::tmp_compound::TmpCompound;
use wz_conformance_ut::tmp::tmp_ind_query::TmpIndQueryPayload;
use wz_conformance_ut::tmp::tmp_ind_reply::TmpIndReplyPayload;
use wz_conformance_ut::tmp::tmp_ind_sample::TmpIndSamplePayload;
use wz_conformance_ut::tmp::tmp_ind_sample_sample_kind::TmpIndSampleSampleKind;
use wz_conformance_ut::tmp::tmp_lower::TmpLower;
use wz_conformance_ut::tmp::tmp_lower_pdu::TmpLowerPdu;
use wz_conformance_ut::tmp::tmp_msg_command::TmpMsgCommandPayload;
use wz_conformance_ut::tmp::tmp_msg_hello::TmpMsgHelloPayload;
use wz_conformance_ut::tmp::tmp_msg_reset::TmpMsgResetPayload;
use wz_conformance_ut::tmp::tmp_msg_run_procedure::TmpMsgRunProcedurePayload;
use wz_conformance_ut::tmp::tmp_proc_periodic_put::TmpProcPeriodicPutPayload;
use wz_conformance_ut::tmp::tmp_report::TmpReport;
use wz_conformance_ut::tmp::tmp_req_get::TmpReqGetPayload;
use wz_conformance_ut::tmp::tmp_req_get_consolidation::TmpReqGetConsolidation;
use wz_conformance_ut::tmp::tmp_req_get_target::TmpReqGetTarget;
use wz_conformance_ut::tmp::tmp_req_keyexpr_declare::TmpReqKeyexprDeclarePayload;
use wz_conformance_ut::tmp::tmp_req_keyexpr_undeclare::TmpReqKeyexprUndeclarePayload;
use wz_conformance_ut::tmp::tmp_req_publisher_declare::TmpReqPublisherDeclarePayload;
use wz_conformance_ut::tmp::tmp_req_publisher_declare_congestion::TmpReqPublisherDeclareCongestion;
use wz_conformance_ut::tmp::tmp_req_publisher_declare_reliability::TmpReqPublisherDeclareReliability;
use wz_conformance_ut::tmp::tmp_req_publisher_delete::TmpReqPublisherDeletePayload;
use wz_conformance_ut::tmp::tmp_req_publisher_put::TmpReqPublisherPutPayload;
use wz_conformance_ut::tmp::tmp_req_publisher_undeclare::TmpReqPublisherUndeclarePayload;
use wz_conformance_ut::tmp::tmp_req_query_end::TmpReqQueryEndPayload;
use wz_conformance_ut::tmp::tmp_req_query_reply::TmpReqQueryReplyPayload;
use wz_conformance_ut::tmp::tmp_req_query_reply_sample_kind::TmpReqQueryReplySampleKind;
use wz_conformance_ut::tmp::tmp_req_queryable_declare::TmpReqQueryableDeclarePayload;
use wz_conformance_ut::tmp::tmp_req_queryable_undeclare::TmpReqQueryableUndeclarePayload;
use wz_conformance_ut::tmp::tmp_req_session_close::TmpReqSessionClosePayload;
use wz_conformance_ut::tmp::tmp_req_session_delete::TmpReqSessionDeletePayload;
use wz_conformance_ut::tmp::tmp_req_session_open::TmpReqSessionOpenPayload;
use wz_conformance_ut::tmp::tmp_req_session_open_session_mode::TmpReqSessionOpenSessionMode;
use wz_conformance_ut::tmp::tmp_req_session_put::TmpReqSessionPutPayload;
use wz_conformance_ut::tmp::tmp_req_session_put_congestion::TmpReqSessionPutCongestion;
use wz_conformance_ut::tmp::tmp_req_session_zid::TmpReqSessionZidPayload;
use wz_conformance_ut::tmp::tmp_req_subscriber_declare::TmpReqSubscriberDeclarePayload;
use wz_conformance_ut::tmp::tmp_req_subscriber_declare_locality::TmpReqSubscriberDeclareLocality;
use wz_conformance_ut::tmp::tmp_req_subscriber_undeclare::TmpReqSubscriberUndeclarePayload;
use wz_conformance_ut::tmp::tmp_req_timestamp_new::TmpReqTimestampNewPayload;
use wz_conformance_ut::tmp::tmp_req_token_declare::TmpReqTokenDeclarePayload;
use wz_conformance_ut::tmp::tmp_req_token_undeclare::TmpReqTokenUndeclarePayload;
use wz_conformance_ut::tmp::tmp_request::TmpRequest;
use wz_conformance_ut::tmp::tmp_result::TmpResult;
use wz_conformance_ut::tmp::tmp_upper::TmpUpper;
use wz_conformance_ut::tmp::tmp_upper_pdu::TmpUpperPdu;
use wz_conformance_ut_c::frame::{write_frame, Frames};
use wz_host_test_support::stall::until;
use zenoh::bytes::Encoding;
use zenoh::handlers::FifoChannelHandler;
use zenoh::pubsub::Subscriber;
use zenoh::qos::{CongestionControl, Priority, Reliability};
use zenoh::sample::{Sample, SampleKind};
use zenoh::{Config, Session, Wait};

/// A get's own time limit on either end, past any run of this test: a get ends by its final reply.
const NEVER: Duration = Duration::from_secs(24 * 3600);

/// The program running, and the test's end of its connection.
pub struct UpperTester {
    child: Child,
    stream: TcpStream,
    frames: Frames,
    sent: u64,
    /// The indications read and not asked for yet.
    indications: VecDeque<TmpReport<Heap>>,
}

impl UpperTester {
    /// The program that the fixture of `tester` builds, started above its library.
    pub fn of(tester: &Tester) -> Self {
        let fixture = tester.fixture.as_deref();
        let program = wz_codegen_build::ensure_fixture(fixture.expect("a tester that is written"));
        Self::started(&program, &tester.implementation, tester.abi.as_deref())
    }

    /// The program started above `implementation`, a hello of this version accepted.
    fn started(program: &Path, implementation: &str, abi: Option<&str>) -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").expect("a listener of the kernel's port");
        let address = listener.local_addr().expect("the port the kernel chose");
        let stream = TcpStream::connect(address).expect("the socket listens before the program");
        stream
            .set_nonblocking(true)
            .expect("a stream that is asked");
        let child = Command::new(program)
            .args(["-", implementation])
            .stdin(Stdio::from(OwnedFd::from(listener)))
            .spawn()
            .unwrap_or_else(|why| panic!("{} did not run: {why}", program.display()));
        let mut upper = Self {
            child,
            stream,
            frames: Frames::new(),
            sent: 0,
            indications: VecDeque::new(),
        };
        upper.send(TmpLowerPdu::Hello(TmpMsgHelloPayload {
            tmp_version: TMP_VERSION,
            suite: text("zenoh"),
        }));
        let TmpUpperPdu::HelloReply(reply) = upper.received("the hello-reply") else {
            panic!("a hello is answered first");
        };
        assert_eq!(reply.refusal, None);
        assert_eq!(reply.implementation.as_str(), implementation);
        assert_eq!(reply.abi, abi.map(text));
        upper
    }

    fn send(&mut self, message: Lower) {
        let encoded = TmpLower {
            pdu: message.into_storage(),
        }
        .encode_to_vec()
        .expect("a message the codec writes");
        write_frame(&mut self.stream, &encoded).expect("the program reads its connection");
    }

    /// The next message of the program. One that ended without it fails here.
    fn received(&mut self, what: &str) -> Upper {
        let Self { stream, frames, .. } = self;
        let frame = until(what, || {
            frames
                .next(stream)
                .unwrap_or_else(|why| panic!("the program ended and left {what} unsaid: {why}"))
        });
        let mut cursor = SceCursor::new(&frame);
        let upper = TmpUpper::decode(&mut cursor).expect("a message of the upper tester");
        assert_eq!(cursor.remaining(), 0, "one message a frame");
        upper.pdu.into_storage()
    }

    /// Sends the message of the next number and returns its confirm; what is indicated before it is
    /// kept.
    fn confirmed(&mut self, message: impl FnOnce(u64) -> Lower) -> Confirm {
        self.sent += 1;
        self.send(message(self.sent));
        loop {
            match self.received("a confirm") {
                TmpUpperPdu::Confirm(confirm) => {
                    assert_eq!(confirm.sequence_number, self.sent);
                    return confirm;
                }
                other => self.indicated(other),
            }
        }
    }

    fn ask(&mut self, request: TmpRequest<Heap>) -> Confirm {
        self.confirmed(|sequence_number| {
            TmpLowerPdu::Command(TmpMsgCommandPayload {
                sequence_number,
                request,
            })
        })
    }

    /// The handle a request that must succeed made.
    pub fn made(&mut self, request: TmpRequest<Heap>) -> u64 {
        let confirm = self.ask(request);
        assert_eq!(answer(&confirm), "Ok");
        confirm.handle.expect("the handle of what was made")
    }

    fn indicated(&mut self, message: Upper) {
        match message {
            TmpUpperPdu::Indication(indication) => {
                self.indications.push_back(indication.report);
            }
            other => panic!("not an indication: {other:?}"),
        }
    }

    /// The first indication not asked for yet that `pick` takes.
    fn indication<T>(&mut self, what: &str, pick: impl Fn(&TmpReport<Heap>) -> Option<T>) -> T {
        loop {
            let found = self.indications.iter().enumerate();
            let found = found
                .filter_map(|(at, report)| Some((at, pick(report)?)))
                .next();
            if let Some((at, picked)) = found {
                self.indications.remove(at);
                return picked;
            }
            let message = self.received(what);
            self.indicated(message);
        }
    }

    pub fn sample(&mut self, of: u64) -> TmpIndSamplePayload<Heap> {
        self.indication("a sample", |report| match report {
            TmpReport::SAMPLE(sample) if sample.subscriber == of => Some(sample.clone()),
            _ => None,
        })
    }

    fn query(&mut self, of: u64) -> TmpIndQueryPayload<Heap> {
        self.indication("a query", |report| match report {
            TmpReport::QUERY(query) if query.queryable == of => Some(query.clone()),
            _ => None,
        })
    }

    /// The replies of the get `of`, once it has ended.
    fn replies(&mut self, of: u64) -> Vec<TmpIndReplyPayload<Heap>> {
        let mut replies = Vec::new();
        loop {
            let next = self.indication("a reply, or the get's end", |report| match report {
                TmpReport::REPLY(reply) if reply.get == of => Some(Some(reply.clone())),
                TmpReport::REPLYEND(end) if end.get == of => Some(None),
                _ => None,
            });
            match next {
                Some(reply) => replies.push(reply),
                None => return replies,
            }
        }
    }

    /// Everything either end of `session`'s link said before this call has arrived at the other.
    pub fn settled(&mut self, session: u64) {
        let get = self.made(get_of(session, "node/value"));
        assert_eq!(self.replies(get).len(), 1);
    }

    /// Ends the connection, which ends the program.
    pub fn end(mut self) {
        drop(self.stream);
        let status = until("the program's end", || {
            self.child.try_wait().expect("the program is this test's")
        });
        assert!(status.success(), "the upper tester ended with {status}");
    }
}

/// A confirm as a row says it: its result, and what the program said of why.
fn answer(confirm: &Confirm) -> String {
    match &confirm.detail {
        Some(detail) => format!("{:?}: {}", confirm.result, detail.as_str()),
        None => format!("{:?}", confirm.result),
    }
}

fn bytes(value: &[u8]) -> Bytes {
    Bytes::from_slice(value).expect("bytes within the protocol's bound")
}

fn key(value: &str) -> SceString<1024, Heap> {
    SceString::from_text(value).expect("a key within the protocol's bound")
}

pub fn open(
    session_mode: TmpReqSessionOpenSessionMode,
    connect_to: Option<Text>,
    listen_on: Option<Text>,
) -> TmpRequest<Heap> {
    TmpRequest::SESSIONOPEN(TmpReqSessionOpenPayload {
        session_mode,
        connect_to,
        listen_on,
        max_message_size: None,
    })
}

/// A client session dialling `at` that rejoins from fragments no message longer than `most` bytes.
pub fn open_rejoining(at: &str, most: u64) -> TmpRequest<Heap> {
    TmpRequest::SESSIONOPEN(TmpReqSessionOpenPayload {
        session_mode: TmpReqSessionOpenSessionMode::Client,
        connect_to: Some(text(at)),
        listen_on: None,
        max_message_size: Some(most),
    })
}

fn publisher_of(session: u64, keyexpr: &str) -> TmpReqPublisherDeclarePayload<Heap> {
    TmpReqPublisherDeclarePayload {
        session,
        keyexpr: key(keyexpr),
        priority: None,
        congestion: None,
        express: None,
        reliability: None,
        advanced: None,
    }
}

fn delete_by(publisher: u64) -> TmpReqPublisherDeletePayload<Heap> {
    TmpReqPublisherDeletePayload {
        publisher,
        attachment: None,
        timestamp_time: None,
        timestamp_id: None,
    }
}

fn put_by(publisher: u64, payload: &[u8]) -> TmpReqPublisherPutPayload<Heap> {
    TmpReqPublisherPutPayload {
        publisher,
        payload: bytes(payload),
        encoding: None,
        attachment: None,
        timestamp_time: None,
        timestamp_id: None,
    }
}

fn put_on(session: u64, keyexpr: &str) -> TmpReqSessionPutPayload<Heap> {
    TmpReqSessionPutPayload {
        session,
        keyexpr: key(keyexpr),
        payload: bytes(b"session-put"),
        encoding: None,
        attachment: None,
        priority: None,
        congestion: None,
        express: None,
    }
}

pub fn subscriber_of(
    session: u64,
    keyexpr: &str,
    locality: Option<TmpReqSubscriberDeclareLocality>,
) -> TmpRequest<Heap> {
    TmpRequest::SUBSCRIBERDECLARE(TmpReqSubscriberDeclarePayload {
        session,
        keyexpr: key(keyexpr),
        locality,
    })
}

fn get_of(session: u64, selector: &str) -> TmpRequest<Heap> {
    TmpRequest::GET(TmpReqGetPayload {
        session,
        selector: text(selector),
        target: None,
        consolidation: None,
        query_timeout: Some(u64::try_from(NEVER.as_millis()).expect("a day")),
        payload: None,
    })
}

fn reply_to(query: u64, is_error: Option<bool>, keyexpr: Option<&str>) -> TmpRequest<Heap> {
    TmpRequest::QUERYREPLY(TmpReqQueryReplyPayload {
        query,
        keyexpr: keyexpr.map(key),
        payload: bytes(b"replied"),
        is_error,
        sample_kind: None,
        attachment: None,
    })
}

/// A reply that deletes, with an attachment beside it.
fn deleted_by(query: u64, keyexpr: &str) -> TmpRequest<Heap> {
    TmpRequest::QUERYREPLY(TmpReqQueryReplyPayload {
        query,
        keyexpr: Some(key(keyexpr)),
        payload: bytes(b""),
        is_error: None,
        sample_kind: Some(TmpReqQueryReplySampleKind::Delete),
        attachment: Some(bytes(b"beside")),
    })
}

fn end_of(query: u64) -> TmpRequest<Heap> {
    TmpRequest::QUERYEND(TmpReqQueryEndPayload { query })
}

/// The node on the other end: a peer that looks for nobody, on a port the kernel chose, with a
/// queryable that answers and one that answers an error, and a subscriber of what the upper tester
/// puts.
pub struct Node {
    pub session: Session,
    pub at: String,
    samples: Subscriber<FifoChannelHandler<Sample>>,
}

impl Node {
    /// The node on the loopback, over the transport `link`.
    pub fn listening(link: &str) -> Self {
        Self::of_batches(link, u16::MAX)
    }

    /// [`Self::listening`], in batches of at most `batch` bytes: it sends a longer message in
    /// fragments.
    pub fn of_batches(link: &str, batch: u16) -> Self {
        let config = Config::from_json5(&format!(
            r#"{{ mode: "peer",
                  listen: {{ endpoints: ["{link}/127.0.0.1:0"] }},
                  transport: {{ link: {{ tx: {{ batch_size: {batch} }} }} }},
                  scouting: {{ multicast: {{ enabled: false }} }} }}"#
        ))
        .expect("a configuration zenoh reads");
        let session = zenoh::open(config).wait().expect("the node opens");
        let locators = session.info().locators().wait();
        let [at] = locators.as_slice() else {
            panic!("one endpoint, one locator: {locators:?}");
        };
        let at = at.to_string();
        session
            .declare_queryable("node/value")
            .callback(|query| {
                let said = query.payload().map(|payload| payload.to_bytes().to_vec());
                let value = [said.unwrap_or_default(), b" answered".to_vec()].concat();
                query.reply("node/value", value).wait().expect("a reply");
            })
            .background()
            .wait()
            .expect("the queryable");
        session
            .declare_queryable("node/error")
            .callback(|query| query.reply_err("refused").wait().expect("an error reply"))
            .background()
            .wait()
            .expect("the queryable of errors");
        let samples = session
            .declare_subscriber("upper/put/**")
            .wait()
            .expect("the subscriber");
        Self {
            session,
            at,
            samples,
        }
    }

    /// The next sample of the upper tester's, which `what` put.
    fn sample(&self, what: &str) -> Sample {
        until(format_args!("the node's sample of {what}"), || {
            self.samples.try_recv().expect("the subscriber is there")
        })
    }
}

/// A TCP address of the loopback for a program to listen on, and the socket that keeps its number.
/// The socket listens to nobody and lets others share its number (`SO_REUSEADDR`), so a listener
/// that asks the same, as zenoh-pico's does, binds beside it and the number is free at no moment.
fn kept_address() -> (socket2::Socket, String) {
    let keeper = socket2::Socket::new(socket2::Domain::IPV4, socket2::Type::STREAM, None)
        .expect("a TCP socket");
    keeper
        .set_reuse_address(true)
        .expect("a number others may share");
    keeper
        .bind(&SocketAddr::from((Ipv4Addr::LOCALHOST, 0)).into())
        .expect("a port of the kernel's");
    let address = keeper.local_addr().expect("the port the kernel chose");
    let address = address.as_socket().expect("an address of the internet");
    (keeper, format!("tcp/{address}"))
}

/// A multicast group on the host's loopback, and a socket that is a member of it. The socket takes a
/// number of the kernel's that nobody shares, and lets others share it once it has it: a session
/// that joins the group binds beside it, and no socket that asks the kernel for a number is given
/// this one.
pub fn a_group() -> (UdpSocket, String) {
    const GROUP: Ipv4Addr = Ipv4Addr::new(224, 0, 0, 233);
    let member = socket2::Socket::new(socket2::Domain::IPV4, socket2::Type::DGRAM, None)
        .expect("a UDP socket");
    member
        .bind(&SocketAddr::from((Ipv4Addr::UNSPECIFIED, 0)).into())
        .expect("a port of the kernel's");
    member
        .set_reuse_address(true)
        .expect("a number others may share");
    let member = UdpSocket::from(member);
    member
        .join_multicast_v4(&GROUP, &Ipv4Addr::LOCALHOST)
        .expect("a member of the group on the loopback");
    member
        .set_nonblocking(true)
        .expect("a socket that is asked");
    let port = member.local_addr().expect("the port the kernel chose");
    let address = SocketAddr::from((GROUP, port.port()));
    (member, format!("udp/{address}#iface=lo"))
}

/// Waits for a datagram on the group of `member` that carries the identifier `zid`.
fn is_told_of(member: &UdpSocket, zid: &[u8]) {
    // The wire carries an id without the zeros at its end.
    let size = zid.iter().rposition(|&byte| byte != 0).expect("an id") + 1;
    let mut datagram = vec![0; usize::from(u16::MAX)];
    until("a datagram of the session on its group", || {
        match member.recv(&mut datagram) {
            Ok(len) => datagram[..len].windows(size).any(|at| *at == zid[..size]),
            Err(why) if why.kind() == ErrorKind::WouldBlock => false,
            Err(why) => panic!("the group is not read: {why}"),
        }
    });
}

/// A peer that dialled `at` and has the session whose identifier is `zid` for a peer.
fn a_peer_of(at: &str, zid: &[u8]) -> Session {
    let config = Config::from_json5(&format!(
        r#"{{ mode: "peer",
              listen: {{ endpoints: [] }},
              connect: {{ endpoints: ["{at}"] }},
              scouting: {{ multicast: {{ enabled: false }} }} }}"#
    ))
    .expect("a configuration zenoh reads");
    let dialling = zenoh::open(config).wait().expect("the dialling peer opens");
    until("the peer that listens, at the one that dials", || {
        let mut peers = dialling.info().peers_zid().wait();
        peers.any(|peer| peer.to_le_bytes() == zid)
    });
    dialling
}

/// What a sample carried apart from its quality of service.
fn carried(sample: &Sample) -> (SampleKind, String, Vec<u8>, Encoding, Option<Vec<u8>>) {
    (
        sample.kind(),
        sample.key_expr().to_string(),
        sample.payload().to_bytes().to_vec(),
        sample.encoding().clone(),
        sample.attachment().map(|bytes| bytes.to_bytes().to_vec()),
    )
}

/// The rows of one run: a request, and what the upper tester answered. Each is printed as it is
/// made, so a run that waits says which row it stands after.
struct Rows<'a> {
    of: &'a str,
    made: Vec<(&'static str, String)>,
}

impl Rows<'_> {
    /// [`Self::ask`] of a request the test waits for the effect of, which must be done.
    fn done(
        &mut self,
        upper: &mut UpperTester,
        what: &'static str,
        request: TmpRequest<Heap>,
    ) -> Confirm {
        let confirm = self.ask(upper, what, request);
        assert_eq!(confirm.result, TmpResult::Ok, "{what}");
        confirm
    }

    fn keep(&mut self, what: &'static str, confirm: &Confirm) {
        let said = answer(confirm);
        println!("{} | {what} | {said}", self.of);
        self.made.push((what, said));
    }

    /// Keeps the indication `what` as a row: one was read and held to what was sent.
    fn indicated(&mut self, what: &'static str) {
        println!("{} | {what} | Ok", self.of);
        self.made.push((what, "Ok".to_owned()));
    }

    /// Asks for `request` and keeps its answer as the row `what`.
    fn ask(
        &mut self,
        upper: &mut UpperTester,
        what: &'static str,
        request: TmpRequest<Heap>,
    ) -> Confirm {
        let confirm = upper.ask(request);
        self.keep(what, &confirm);
        confirm
    }
}

/// Asks everything of the upper tester `of` of the suite's file, the program its fixture builds, and
/// holds its answers, row by row, to those the file states of it. The answers, a line a row, are
/// handed back for a test that has two of them.
pub fn holds(of: &str) -> Vec<String> {
    let file = UpperTesterFile::committed().expect("the suite's file of the upper testers");
    let tester = file.tester(of).expect("a tester the suite's file names");
    let expected = file.rows_of(tester);
    let seen = every_primitive(of, UpperTester::of(tester));
    for ((what, said), (held_what, held)) in seen.iter().zip(&expected) {
        assert_eq!(what, held_what);
        // A handle's number is the run's, so a handle nothing has is held by the result alone.
        let same = said == held || (*held == "UnknownHandle" && said.starts_with(held));
        assert!(same, "{of}, {what}: {said}, and it is held to: {held}");
    }
    assert_eq!(seen.len(), expected.len());
    let lines = seen.iter().map(|(what, said)| format!("{what}: {said}"));
    lines.collect()
}

/// What the node saw a sample stamped with: the time, and the id without the zeros at its end, as the
/// wire carries it.
fn stamp_of(sample: &Sample) -> (Option<u64>, Option<Bytes>) {
    let stamp = sample.timestamp().expect("the timestamp of the sample");
    let id = stamp.get_id();
    (
        Some(stamp.get_time().as_u64()),
        Some(bytes(&id.to_le_bytes()[..id.size()])),
    )
}

/// Every service primitive asked of `upper`, in the order the rows are listed.
fn every_primitive(of: &str, mut upper: UpperTester) -> Vec<(&'static str, String)> {
    let node = Node::listening("tcp");
    let mut rows = Rows {
        of,
        made: Vec::new(),
    };

    let (_router_keeper, router_at) = kept_address();
    rows.ask(
        &mut upper,
        "SESSION-OPEN router listen-on",
        // Its own address: a router that is given none may open one written down.
        open(
            TmpReqSessionOpenSessionMode::Router,
            None,
            Some(text(&router_at)),
        ),
    );
    let connect = Some(text(&node.at));
    let session = rows
        .ask(
            &mut upper,
            "SESSION-OPEN client connect-to",
            open(TmpReqSessionOpenSessionMode::Client, connect, None),
        )
        .handle
        .expect("the session every row below needs");
    let zid_of = |session| TmpRequest::SESSIONZID(TmpReqSessionZidPayload { session });
    let zid = rows.ask(&mut upper, "SESSION-ZID", zid_of(session));
    assert_eq!(zid.answer.map(|zid| zid.as_slice().len()), Some(16));

    let keyexpr = |session| {
        TmpRequest::KEYEXPRDECLARE(TmpReqKeyexprDeclarePayload {
            session,
            keyexpr: key("upper/declared"),
        })
    };
    let undeclared =
        |keyexpr| TmpRequest::KEYEXPRUNDECLARE(TmpReqKeyexprUndeclarePayload { keyexpr });
    let declared = rows.ask(&mut upper, "KEYEXPR-DECLARE", keyexpr(session));
    let declared = declared.handle.expect("a key expression");
    rows.ask(&mut upper, "KEYEXPR-UNDECLARE", undeclared(declared));

    publications(&mut rows, &mut upper, session, &node);
    subscriptions(&mut rows, &mut upper, session, &node);
    queries(&mut rows, &mut upper, session, &node);
    tokens(&mut rows, &mut upper, session, &node);

    // What a session leaves behind when it is closed before its entities.
    let left_key = upper.made(keyexpr(session));
    let left_publisher = upper.made(TmpRequest::PUBLISHERDECLARE(publisher_of(
        session,
        "upper/put/left",
    )));
    let left_subscriber = upper.made(subscriber_of(session, "node/left", None));
    let close = || TmpRequest::SESSIONCLOSE(TmpReqSessionClosePayload { session });
    rows.ask(&mut upper, "SESSION-CLOSE", close());
    rows.ask(&mut upper, "SESSION-CLOSE again", close());
    rows.ask(
        &mut upper,
        "PUBLISHER-PUT after SESSION-CLOSE",
        TmpRequest::PUBLISHERPUT(put_by(left_publisher, b"late")),
    );
    let subscriber = TmpReqSubscriberUndeclarePayload {
        subscriber: left_subscriber,
    };
    rows.ask(
        &mut upper,
        "SUBSCRIBER-UNDECLARE after SESSION-CLOSE",
        TmpRequest::SUBSCRIBERUNDECLARE(subscriber),
    );
    rows.ask(
        &mut upper,
        "SUBSCRIBER-UNDECLARE again",
        TmpRequest::SUBSCRIBERUNDECLARE(subscriber),
    );
    rows.ask(
        &mut upper,
        "KEYEXPR-UNDECLARE after SESSION-CLOSE",
        undeclared(left_key),
    );

    let peer = |at: &str| open(TmpReqSessionOpenSessionMode::Peer, None, Some(text(at)));
    rows.ask(
        &mut upper,
        "SESSION-OPEN peer listen-on port 0",
        peer("tcp/127.0.0.1:0"),
    );
    let (_keeper, address) = kept_address();
    let listening = rows
        .done(&mut upper, "SESSION-OPEN peer listen-on", peer(&address))
        .handle
        .expect("the session that listens");
    let zid = upper.ask(zid_of(listening)).answer.expect("its identifier");
    // It stays until the last request: a declaration that meets a peer on its way out fails on
    // zenoh-pico, which writes to it before it has read that the peer is gone.
    let dialling = a_peer_of(&address, zid.as_slice());
    upper.made(keyexpr(listening));
    upper.made(subscriber_of(listening, "node/left", None));
    let (member, group) = a_group();
    let joined = rows.ask(
        &mut upper,
        "SESSION-OPEN peer listen-on group",
        peer(&group),
    );
    if let Some(joined) = joined.handle {
        let zid = upper.ask(zid_of(joined)).answer.expect("its identifier");
        is_told_of(&member, zid.as_slice());
    }
    let by_datagram = Node::listening("udp");
    let connect = Some(text(&by_datagram.at));
    let dialled = rows.ask(
        &mut upper,
        "SESSION-OPEN client connect-to datagram",
        open(TmpReqSessionOpenSessionMode::Client, connect, None),
    );
    if let Some(dialled) = dialled.handle {
        upper.settled(dialled);
    }
    let limited = rows.ask(
        &mut upper,
        "SESSION-OPEN client connect-to max-message-size",
        open_rejoining(&node.at, 2000),
    );
    if let Some(limited) = limited.handle {
        upper.settled(limited);
    }
    let reset = upper
        .confirmed(|sequence_number| TmpLowerPdu::Reset(TmpMsgResetPayload { sequence_number }));
    rows.keep("reset", &reset);
    dialling.close().wait().expect("the dialling peer closes");
    upper.end();
    rows.made
}

fn publications(rows: &mut Rows, upper: &mut UpperTester, session: u64, node: &Node) {
    let declared = TmpReqPublisherDeclarePayload {
        priority: Some(2),
        congestion: Some(TmpReqPublisherDeclareCongestion::Block),
        express: Some(true),
        ..publisher_of(session, "upper/put/a")
    };
    let publisher = rows
        .ask(
            upper,
            "PUBLISHER-DECLARE priority congestion express",
            TmpRequest::PUBLISHERDECLARE(declared),
        )
        .handle
        .expect("the publisher the rows below need");
    rows.ask(
        upper,
        "PUBLISHER-DECLARE priority 8",
        TmpRequest::PUBLISHERDECLARE(TmpReqPublisherDeclarePayload {
            priority: Some(8),
            ..publisher_of(session, "upper/put/b")
        }),
    );
    // A publisher puts nothing until its session knows a subscriber of its key.
    upper.settled(session);
    rows.done(
        upper,
        "PUBLISHER-PUT encoding attachment",
        TmpRequest::PUBLISHERPUT(TmpReqPublisherPutPayload {
            encoding: Some(text("text/plain")),
            attachment: Some(bytes(b"beside")),
            ..put_by(publisher, b"one")
        }),
    );
    let put = node.sample("PUBLISHER-PUT");
    assert_eq!(
        carried(&put),
        (
            SampleKind::Put,
            "upper/put/a".to_owned(),
            b"one".to_vec(),
            Encoding::TEXT_PLAIN,
            Some(b"beside".to_vec())
        )
    );
    assert_eq!(
        (put.priority(), put.congestion_control(), put.express()),
        (Priority::InteractiveHigh, CongestionControl::Block, true)
    );
    let made = rows.done(
        upper,
        "TIMESTAMP-NEW",
        TmpRequest::TIMESTAMPNEW(TmpReqTimestampNewPayload { session }),
    );
    let made = (made.timestamp_time, made.timestamp_id);
    rows.done(
        upper,
        "PUBLISHER-PUT timestamp",
        TmpRequest::PUBLISHERPUT(TmpReqPublisherPutPayload {
            timestamp_time: made.0,
            timestamp_id: made.1.clone(),
            ..put_by(publisher, b"stamped")
        }),
    );
    assert_eq!(stamp_of(&node.sample("PUBLISHER-PUT timestamp")), made);
    let foreign = (Some(7), Some(bytes(&[1, 2])));
    let stamped = rows.ask(
        upper,
        "PUBLISHER-PUT timestamp of another clock",
        TmpRequest::PUBLISHERPUT(TmpReqPublisherPutPayload {
            timestamp_time: foreign.0,
            timestamp_id: foreign.1.clone(),
            ..put_by(publisher, b"stamped")
        }),
    );
    if stamped.result == TmpResult::Ok {
        let put = node.sample("PUBLISHER-PUT timestamp of another clock");
        assert_eq!(stamp_of(&put), foreign);
    }
    rows.done(
        upper,
        "PUBLISHER-DELETE timestamp",
        TmpRequest::PUBLISHERDELETE(TmpReqPublisherDeletePayload {
            timestamp_time: made.0,
            timestamp_id: made.1.clone(),
            ..delete_by(publisher)
        }),
    );
    let delete = node.sample("PUBLISHER-DELETE timestamp");
    assert_eq!(
        (delete.kind(), stamp_of(&delete)),
        (SampleKind::Delete, made)
    );
    let attached = rows.ask(
        upper,
        "PUBLISHER-DELETE attachment",
        TmpRequest::PUBLISHERDELETE(TmpReqPublisherDeletePayload {
            attachment: Some(bytes(b"beside")),
            ..delete_by(publisher)
        }),
    );
    if attached.result == TmpResult::Ok {
        let delete = node.sample("PUBLISHER-DELETE attachment");
        assert_eq!(delete.kind(), SampleKind::Delete);
        let beside = delete.attachment().map(|bytes| bytes.to_bytes().to_vec());
        assert_eq!(beside.as_deref(), Some(&b"beside"[..]));
    }
    // No refused request reached the node: the next sample is this delete.
    rows.done(
        upper,
        "PUBLISHER-DELETE",
        TmpRequest::PUBLISHERDELETE(delete_by(publisher)),
    );
    let delete = node.sample("PUBLISHER-DELETE");
    assert_eq!(
        (delete.kind(), delete.key_expr().as_str()),
        (SampleKind::Delete, "upper/put/a")
    );
    assert!(delete.attachment().is_none());
    let periodic = upper.confirmed(|sequence_number| {
        TmpLowerPdu::RunProcedure(TmpMsgRunProcedurePayload {
            sequence_number,
            compound: TmpCompound::PeriodicPut(TmpProcPeriodicPutPayload {
                publisher,
                count: 3,
                period_us: 10,
                payload_size: 8,
            }),
        })
    });
    rows.keep("periodic-put", &periodic);
    assert_eq!(periodic.result, TmpResult::Ok);
    for _ in 0..3 {
        assert_eq!(node.sample("periodic-put").payload().len(), 8);
    }
    rows.ask(
        upper,
        "PUBLISHER-UNDECLARE",
        TmpRequest::PUBLISHERUNDECLARE(TmpReqPublisherUndeclarePayload { publisher }),
    );

    let reliability = rows.ask(
        upper,
        "PUBLISHER-DECLARE reliability",
        TmpRequest::PUBLISHERDECLARE(TmpReqPublisherDeclarePayload {
            reliability: Some(TmpReqPublisherDeclareReliability::BestEffort),
            ..publisher_of(session, "upper/put/best")
        }),
    );
    if let Some(publisher) = reliability.handle {
        upper.settled(session);
        let put = upper.ask(TmpRequest::PUBLISHERPUT(put_by(publisher, b"best")));
        assert_eq!(answer(&put), "Ok");
        let put = node.sample("the best-effort PUBLISHER-PUT");
        assert_eq!(put.reliability(), Reliability::BestEffort);
    }

    let advanced = rows.ask(
        upper,
        "PUBLISHER-DECLARE advanced",
        TmpRequest::PUBLISHERDECLARE(TmpReqPublisherDeclarePayload {
            advanced: Some(true),
            ..publisher_of(session, "upper/put/advanced")
        }),
    );
    if let Some(publisher) = advanced.handle {
        upper.settled(session);
        let put = upper.ask(TmpRequest::PUBLISHERPUT(put_by(publisher, b"numbered")));
        assert_eq!(answer(&put), "Ok");
        let put = node.sample("the PUBLISHER-PUT of an advanced publisher");
        assert_eq!(put.payload().to_bytes(), &b"numbered"[..]);
        let delete = upper.ask(TmpRequest::PUBLISHERDELETE(delete_by(publisher)));
        assert_eq!(answer(&delete), "Ok");
        let delete = node.sample("the PUBLISHER-DELETE of an advanced publisher");
        assert_eq!(delete.kind(), SampleKind::Delete);
        let undeclared = upper.ask(TmpRequest::PUBLISHERUNDECLARE(
            TmpReqPublisherUndeclarePayload { publisher },
        ));
        assert_eq!(answer(&undeclared), "Ok");
    }

    rows.done(
        upper,
        "SESSION-PUT encoding attachment priority congestion express",
        TmpRequest::SESSIONPUT(TmpReqSessionPutPayload {
            encoding: Some(text("application/json")),
            attachment: Some(bytes(b"beside")),
            priority: Some(7),
            congestion: Some(TmpReqSessionPutCongestion::Block),
            express: Some(true),
            ..put_on(session, "upper/put/c")
        }),
    );
    let put = node.sample("SESSION-PUT");
    assert_eq!(
        carried(&put),
        (
            SampleKind::Put,
            "upper/put/c".to_owned(),
            b"session-put".to_vec(),
            Encoding::APPLICATION_JSON,
            Some(b"beside".to_vec())
        )
    );
    assert_eq!(
        (put.priority(), put.congestion_control(), put.express()),
        (Priority::Background, CongestionControl::Block, true)
    );
    rows.ask(
        upper,
        "SESSION-PUT priority 0",
        TmpRequest::SESSIONPUT(TmpReqSessionPutPayload {
            priority: Some(0),
            ..put_on(session, "upper/put/c")
        }),
    );
    rows.done(
        upper,
        "SESSION-DELETE",
        TmpRequest::SESSIONDELETE(TmpReqSessionDeletePayload {
            session,
            keyexpr: key("upper/put/c"),
        }),
    );
    assert_eq!(node.sample("SESSION-DELETE").kind(), SampleKind::Delete);
}

fn subscriptions(rows: &mut Rows, upper: &mut UpperTester, session: u64, node: &Node) {
    let declared = rows.done(
        upper,
        "SUBSCRIBER-DECLARE",
        subscriber_of(session, "node/put", None),
    );
    let subscriber = declared.handle.expect("the subscriber the rows below need");
    upper.settled(session);

    let put = |payload: &'static str| node.session.put("node/put", payload);
    put("plain").wait().expect("a put of the node");
    let plain = upper.sample(subscriber);
    assert_eq!(
        (plain.sample_kind, plain.payload.as_slice()),
        (TmpIndSampleSampleKind::Put, &b"plain"[..])
    );
    assert_eq!(
        (plain.encoding, plain.attachment),
        (None, None),
        "the default encoding is the absence of one"
    );
    assert_eq!((plain.timestamp_time, plain.timestamp_id), (None, None));
    let stamp = node.session.new_timestamp();
    put("full")
        .encoding(Encoding::TEXT_PLAIN)
        .attachment("beside")
        .priority(Priority::DataHigh)
        .timestamp(stamp)
        .wait()
        .expect("a put of the node");
    let full = upper.sample(subscriber);
    assert_eq!(full.encoding, Some(text("text/plain")));
    assert_eq!(full.attachment, Some(bytes(b"beside")));
    assert_eq!(full.priority, Some(4));
    assert_eq!(full.timestamp_time, Some(stamp.get_time().as_u64()));
    // The wire carries an id without the zeros at its end.
    let id = stamp.get_id();
    assert_eq!(
        full.timestamp_id,
        Some(bytes(&id.to_le_bytes()[..id.size()]))
    );
    node.session
        .delete("node/put")
        .wait()
        .expect("a delete of the node");
    let delete = upper.sample(subscriber);
    assert_eq!(delete.sample_kind, TmpIndSampleSampleKind::Delete);
    assert_eq!(delete.keyexpr.as_str(), "node/put");
    rows.indicated("SAMPLE");

    rows.ask(
        upper,
        "SUBSCRIBER-UNDECLARE",
        TmpRequest::SUBSCRIBERUNDECLARE(TmpReqSubscriberUndeclarePayload { subscriber }),
    );
    rows.ask(
        upper,
        "SUBSCRIBER-DECLARE locality",
        subscriber_of(
            session,
            "node/remote",
            Some(TmpReqSubscriberDeclareLocality::Remote),
        ),
    );
}

fn queries(rows: &mut Rows, upper: &mut UpperTester, session: u64, node: &Node) {
    let declared = rows.done(
        upper,
        "QUERYABLE-DECLARE complete",
        TmpRequest::QUERYABLEDECLARE(TmpReqQueryableDeclarePayload {
            session,
            keyexpr: key("upper/query"),
            complete: Some(true),
        }),
    );
    let queryable = declared.handle.expect("the queryable the rows below need");
    upper.settled(session);

    // One query of the node, answered as the rows say it, ended, and what the node had of it.
    type Answers<'a> = &'a dyn Fn(u64) -> Vec<(&'static str, TmpRequest<Heap>)>;
    let mut queried = |payload: Option<&'static str>, answers: Answers| {
        let get = node.session.get("upper/query?x=1").timeout(NEVER);
        let get = match payload {
            Some(payload) => get.payload(payload),
            None => get,
        };
        let replies = get.wait().expect("a get of the node");
        let query = upper.query(queryable);
        assert_eq!(query.selector.as_str(), "upper/query?x=1");
        assert_eq!(
            query.payload,
            payload.map(|payload| bytes(payload.as_bytes()))
        );
        for (what, request) in answers(query.query) {
            rows.ask(upper, what, request);
        }
        // The rows end the query or leave that to this.
        let ended = upper.ask(end_of(query.query)).result;
        assert!(matches!(ended, TmpResult::Ok | TmpResult::UnknownHandle));
        let mut had = Vec::new();
        until("the end of the node's get", || loop {
            match replies.try_recv() {
                Ok(Some(reply)) => had.push(match reply.into_result() {
                    Ok(sample) => format!(
                        "{} {} {}",
                        sample.kind(),
                        sample.key_expr(),
                        sample.payload().len()
                    ),
                    Err(error) => format!("error {}", error.payload().len()),
                }),
                Ok(None) => return false,
                Err(_) => return true,
            }
        });
        had
    };
    let replied = queried(Some("asked"), &|query| {
        vec![
            (
                "QUERY-REPLY keyexpr",
                reply_to(query, None, Some("upper/query")),
            ),
            ("QUERY-END", end_of(query)),
        ]
    });
    assert_eq!(replied, ["PUT upper/query 7"]);
    // Whether the attachment reaches the node is a test case's to judge.
    let deleted = queried(None, &|query| {
        vec![(
            "QUERY-REPLY sample-kind attachment",
            deleted_by(query, "upper/query"),
        )]
    });
    assert_eq!(deleted, ["DELETE upper/query 0"]);
    let refused = queried(None, &|query| {
        vec![
            (
                "QUERY-REPLY is-error keyexpr",
                reply_to(query, Some(true), Some("upper/query")),
            ),
            ("QUERY-REPLY is-error", reply_to(query, Some(true), None)),
        ]
    });
    assert_eq!(refused, ["error 7"]);
    rows.indicated("QUERY");
    rows.ask(
        upper,
        "QUERYABLE-UNDECLARE",
        TmpRequest::QUERYABLEUNDECLARE(TmpReqQueryableUndeclarePayload { queryable }),
    );

    let TmpRequest::GET(plain) = get_of(session, "node/value") else {
        unreachable!("a get");
    };
    let get = rows.done(
        upper,
        "GET target consolidation query-timeout payload",
        TmpRequest::GET(TmpReqGetPayload {
            target: Some(TmpReqGetTarget::AllMatching),
            consolidation: Some(TmpReqGetConsolidation::NoConsolidation),
            payload: Some(bytes(b"asked")),
            ..plain
        }),
    );
    let replies = upper.replies(get.handle.expect("a get"));
    let [reply] = replies.as_slice() else {
        panic!("one queryable, one reply: {replies:?}");
    };
    assert_eq!(
        (reply.is_error, reply.keyexpr.as_ref().map(|k| k.as_str())),
        (false, Some("node/value"))
    );
    assert_eq!(reply.payload.as_slice(), b"asked answered");
    let failed = upper.made(get_of(session, "node/error"));
    let replies = upper.replies(failed);
    let [error] = replies.as_slice() else {
        panic!("one queryable, one reply: {replies:?}");
    };
    assert_eq!((error.is_error, &error.keyexpr), (true, &None));
    assert_eq!(error.payload.as_slice(), b"refused");
    rows.indicated("REPLY");
    rows.indicated("REPLY-END");
}

fn tokens(rows: &mut Rows, upper: &mut UpperTester, session: u64, node: &Node) {
    let alive = node
        .session
        .liveliness()
        .declare_subscriber("upper/token")
        .wait()
        .expect("a subscriber of the token");
    let token = rows.done(
        upper,
        "TOKEN-DECLARE",
        TmpRequest::TOKENDECLARE(TmpReqTokenDeclarePayload {
            session,
            keyexpr: key("upper/token"),
        }),
    );
    let seen =
        |what: &str| until(what, || alive.try_recv().expect("the subscriber is there")).kind();
    assert_eq!(seen("the token at the node"), SampleKind::Put);
    let token = token.handle.expect("a token");
    rows.done(
        upper,
        "TOKEN-UNDECLARE",
        TmpRequest::TOKENUNDECLARE(TmpReqTokenUndeclarePayload { token }),
    );
    assert_eq!(seen("the token's end at the node"), SampleKind::Delete);
}

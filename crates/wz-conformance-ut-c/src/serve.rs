// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The upper tester on one TMP connection: each frame of the lower tester answered, and what the
//! callbacks observed indicated between frames, on one thread.

use std::ffi::{c_char, c_int, CStr};
use std::io::{self, ErrorKind, Read, Write};
use std::net::TcpListener;
use std::sync::Arc;
use std::time::Duration;

use wz_conformance_ut::executor::{read, write, Adapter, Executor, Upper};

use crate::adapter::{identity_of, CAdapter, WzutAdapter};
use crate::frame::{write_frame, Frames};
use crate::observer::Observer;

/// How long a read of the connection waits before what was observed is indicated.
const POLL: Duration = Duration::from_millis(2);

/// Answers the lower tester on `stream` until it ends the stream. A frame that is no message and
/// whose sequence number cannot be read ends it too, as an error (`InvalidData`). However it
/// ends, every entity is taken back, the queries still queued included.
pub fn serve<A: Adapter>(
    executor: &mut Executor<A>,
    observer: &Observer<A::Entity>,
    stream: &mut (impl Read + Write),
) -> io::Result<()> {
    let ended = answer(executor, observer, stream);
    executor.close();
    // After the close nothing is indicated and a query is released.
    for (at_ns, observation) in observer.drain().observations {
        let _ = executor.observed(at_ns, observation);
    }
    match ended {
        Err(e) if e.kind() == ErrorKind::UnexpectedEof => Ok(()),
        ended => ended,
    }
}

fn answer<A: Adapter>(
    executor: &mut Executor<A>,
    observer: &Observer<A::Entity>,
    stream: &mut (impl Read + Write),
) -> io::Result<()> {
    let mut frames = Frames::new();
    loop {
        let drained = observer.drain();
        for (at_ns, observation) in drained.observations {
            if let Some(indication) = executor.observed(at_ns, observation) {
                send(stream, indication)?;
            }
        }
        if let Some(lost) = executor.lost(observer.now_ns(), drained.lost) {
            send(stream, lost)?;
        }
        let Some(frame) = frames.next(stream)? else {
            continue;
        };
        let reply = match read(&frame) {
            Ok(message) => executor.receive(&message),
            Err(why) => executor.unreadable(&frame, &why).ok_or_else(|| {
                io::Error::new(
                    ErrorKind::InvalidData,
                    format!("a frame that is no message and has no sequence number: {why:?}"),
                )
            })?,
        };
        send(stream, reply)?;
    }
}

fn send(stream: &mut impl Write, message: Upper) -> io::Result<()> {
    let encoded = write(message).map_err(|e| {
        io::Error::new(
            ErrorKind::InvalidData,
            format!("a message the codec refuses: {e:?}"),
        )
    })?;
    write_frame(stream, &encoded)
}

/// `wzut_identity`.
#[repr(C)]
pub struct WzutIdentity {
    pub implementation: *const c_char,
    pub abi: *const c_char,
    pub statement_digest: *const c_char,
    pub statement_holds: bool,
}

/// The address that names the listening socket the program was started with as its standard input:
/// whoever starts the program binds it, so no port is chosen twice and a connection made before the
/// program accepts waits in the socket.
pub const GIVEN: &str = "-";

/// The socket the lower tester connects to: [`GIVEN`]'s, or one bound to `address`.
fn listener(address: &str) -> Result<TcpListener, String> {
    if address == GIVEN {
        return given_listener();
    }
    TcpListener::bind(address).map_err(|e| format!("listen on {address}: {e}"))
}

#[cfg(unix)]
fn given_listener() -> Result<TcpListener, String> {
    socket_of(io::stdin()).map_err(|e| format!("standard input is no listening socket: {e}"))
}

#[cfg(not(unix))]
fn given_listener() -> Result<TcpListener, String> {
    Err("a listening socket as standard input is a Unix program's".into())
}

/// The socket `descriptor` names, by a descriptor of its own.
#[cfg(unix)]
fn socket_of(descriptor: impl std::os::fd::AsFd) -> io::Result<TcpListener> {
    let listener = TcpListener::from(descriptor.as_fd().try_clone_to_owned()?);
    // Answers an error for a descriptor that is no socket.
    listener.local_addr()?;
    Ok(listener)
}

/// Listens on `address` ([`GIVEN`] or a host and a port), takes one connection of the lower tester
/// and answers it with `adapter`, whose callbacks report to `observer`, until the lower tester
/// closes it. A failure says what was refused, or which connection failed and why.
pub fn listen_and_serve<A: Adapter>(
    address: &str,
    adapter: A,
    observer: &Observer<A::Entity>,
) -> Result<(), String> {
    let listener = listener(address)?;
    let (mut stream, peer) = listener
        .accept()
        .map_err(|e| format!("accept on {address}: {e}"))?;
    stream
        .set_read_timeout(Some(POLL))
        .and_then(|()| stream.set_nodelay(true))
        .map_err(|e| format!("the connection of {peer}: {e}"))?;
    serve(&mut Executor::new(adapter), observer, &mut stream)
        .map_err(|e| format!("the connection of {peer}: {e}"))
}

/// `wzut_serve`: listens on `listen_address` (or, for `-`, on the listening socket that is the
/// program's standard input), takes one connection of the lower tester and
/// answers it with the program's `adapter` until the lower tester closes it, the callbacks' queue
/// holding `queue_capacity` observations. 0 when the lower tester closed the connection; -1, with
/// why on stderr, when the arguments are refused or the connection failed.
///
/// # Safety
///
/// `adapter` and `identity` point at the header's structures, their texts NUL-terminated, and
/// `listen_address` is a NUL-terminated text; each is alive for the call, and the adapter's
/// functions are callable from this thread and its callbacks from any.
#[no_mangle]
pub unsafe extern "C" fn wzut_serve(
    adapter: *const WzutAdapter,
    identity: *const WzutIdentity,
    listen_address: *const c_char,
    queue_capacity: usize,
) -> c_int {
    // SAFETY: the caller's.
    match unsafe { serve_c(adapter, identity, listen_address, queue_capacity) } {
        Ok(()) => 0,
        Err(why) => {
            eprintln!("wzut_serve: {why}");
            -1
        }
    }
}

/// # Safety
///
/// As [`wzut_serve`].
unsafe fn serve_c(
    adapter: *const WzutAdapter,
    identity: *const WzutIdentity,
    listen_address: *const c_char,
    queue_capacity: usize,
) -> Result<(), String> {
    if adapter.is_null() || identity.is_null() || listen_address.is_null() {
        return Err("the adapter, the identity and the address are required".into());
    }
    if queue_capacity == 0 {
        return Err("a queue of no observation".into());
    }
    // SAFETY: the caller's: each pointer is non-NULL and alive for the call.
    let (functions, identity, address) = unsafe {
        let identity = &*identity;
        (
            *adapter,
            identity_of(
                identity.implementation,
                identity.abi,
                identity.statement_digest,
                identity.statement_holds,
            ),
            CStr::from_ptr(listen_address)
                .to_string_lossy()
                .into_owned(),
        )
    };
    let observer = Arc::new(Observer::new(queue_capacity));
    let adapter = CAdapter::new(functions, identity, Arc::clone(&observer))
        .map_err(|refused| format!("the adapter is refused: {refused:?}"))?;
    listen_and_serve(&address, adapter, &observer)
}

#[cfg(test)]
mod tests {
    use std::collections::VecDeque;

    use sce_forge_runtime::codec::SceCursor;
    use sce_forge_runtime::portable::Heap;
    use wz_conformance_ut::executor::{text, Failure, Identity, Lower, Observation, TMP_VERSION};
    use wz_conformance_ut::tmp::tmp_lower::TmpLower;
    use wz_conformance_ut::tmp::tmp_lower_message::TmpLowerMessage;
    use wz_conformance_ut::tmp::tmp_msg_command::TmpMsgCommandPayload;
    use wz_conformance_ut::tmp::tmp_msg_hello::TmpMsgHelloPayload;
    use wz_conformance_ut::tmp::tmp_req_get::TmpReqGetPayload;
    use wz_conformance_ut::tmp::tmp_req_session_close::TmpReqSessionClosePayload;
    use wz_conformance_ut::tmp::tmp_req_session_open::TmpReqSessionOpenPayload;
    use wz_conformance_ut::tmp::tmp_req_session_open_session_mode::TmpReqSessionOpenSessionMode;
    use wz_conformance_ut::tmp::tmp_request::TmpRequest;
    use wz_conformance_ut::tmp::tmp_result::TmpResult;
    use wz_conformance_ut::tmp::tmp_upper::TmpUpper;
    use wz_conformance_ut::tmp::tmp_upper_message::TmpUpperMessage;

    use super::*;

    /// Sessions and gets, each the handle it was given; what is released is recorded. A get ends
    /// within its call, as one that reached nobody or failed does: its closure's drop reports the
    /// end before the get answers, and `get_fails` makes it answer failed after.
    struct Sessions {
        released: Vec<u64>,
        observer: Arc<Observer<u64>>,
        get_fails: bool,
    }

    impl Adapter for Sessions {
        type Entity = u64;

        fn identity(&self) -> Identity {
            Identity {
                implementation: text("sessions"),
                abi: None,
                statement_digest: None,
                pics: None,
                statement_holds: true,
            }
        }

        fn release(&mut self, entity: u64) {
            self.released.push(entity);
        }

        fn now_ns(&self) -> u64 {
            0
        }

        fn wait_until_ns(&mut self, _instant: u64) {}

        fn session_open(
            &mut self,
            _request: &TmpReqSessionOpenPayload<Heap>,
            handle: u64,
        ) -> Result<u64, Failure> {
            Ok(handle)
        }

        fn get(
            &mut self,
            _session: &mut u64,
            _request: &TmpReqGetPayload<Heap>,
            handle: u64,
        ) -> Result<u64, Failure> {
            assert!(self.observer.observe(Observation::ReplyEnd { get: handle }));
            if self.get_fails {
                return Err(Failure::with_detail(TmpResult::Failed, "z_get"));
            }
            Ok(handle)
        }
    }

    /// What the lower tester's side of the connection does at one read.
    enum Step {
        /// Sends these bytes.
        Bytes(Vec<u8>),
        /// Sends nothing at this read, and a callback observes this meanwhile.
        Observe(Observation<u64>),
        /// Sends nothing at this read, and a callback's observation is lost meanwhile.
        Lose,
    }

    /// A connection that reads its steps and then ends, and keeps what is written to it.
    struct Script<'o> {
        steps: VecDeque<Step>,
        observer: &'o Observer<u64>,
        written: Vec<u8>,
    }

    impl Read for Script<'_> {
        fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
            match self.steps.pop_front() {
                None => Ok(0),
                Some(Step::Bytes(bytes)) => {
                    assert!(bytes.len() <= buf.len(), "a step fits one read");
                    buf[..bytes.len()].copy_from_slice(&bytes);
                    Ok(bytes.len())
                }
                Some(Step::Observe(observation)) => {
                    assert!(self.observer.observe(observation));
                    Err(ErrorKind::WouldBlock.into())
                }
                Some(Step::Lose) => {
                    self.observer.lose();
                    Err(ErrorKind::WouldBlock.into())
                }
            }
        }
    }

    impl Write for Script<'_> {
        fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
            self.written.extend_from_slice(buf);
            Ok(buf.len())
        }

        fn flush(&mut self) -> io::Result<()> {
            Ok(())
        }
    }

    fn framed(message: Lower) -> Step {
        let encoded = TmpLower {
            pdu: message.into_storage(),
        }
        .encode_to_vec()
        .expect("encode");
        framed_bytes(&encoded)
    }

    fn framed_bytes(encoded: &[u8]) -> Step {
        let mut frame = Vec::new();
        write_frame(&mut frame, encoded).expect("a frame");
        Step::Bytes(frame)
    }

    fn hello() -> Step {
        framed(TmpLowerMessage::Hello(TmpMsgHelloPayload {
            tmp_version: TMP_VERSION,
            suite: text("zenoh"),
        }))
    }

    fn command(number: u64, request: TmpRequest<Heap>) -> Step {
        framed(TmpLowerMessage::Command(TmpMsgCommandPayload {
            sequence_number: number,
            request,
        }))
    }

    fn open() -> TmpRequest<Heap> {
        TmpRequest::SESSIONOPEN(TmpReqSessionOpenPayload {
            session_mode: TmpReqSessionOpenSessionMode::Peer,
            connect_to: None,
            listen_on: None,
        })
    }

    fn get(session: u64) -> TmpRequest<Heap> {
        TmpRequest::GET(TmpReqGetPayload {
            session,
            selector: text("a/b"),
            target: None,
            consolidation: None,
            query_timeout: None,
            payload: None,
        })
    }

    #[test]
    fn an_address_that_is_none_is_refused_by_its_name() {
        let observer = Arc::new(Observer::new(1));
        let adapter = Sessions {
            released: Vec::new(),
            observer: Arc::clone(&observer),
            get_fails: false,
        };
        let refused = listen_and_serve("no address", adapter, &observer).expect_err("refused");
        assert!(refused.starts_with("listen on no address: "), "{refused}");
    }

    #[cfg(unix)]
    #[test]
    fn a_given_socket_is_listened_on_and_what_is_no_socket_is_refused() {
        let bound = TcpListener::bind("127.0.0.1:0").expect("bind");
        let given = socket_of(&bound).expect("the socket");
        assert_eq!(given.local_addr().unwrap(), bound.local_addr().unwrap());
        let file = std::fs::File::open("/dev/null").expect("open");
        socket_of(file).expect_err("no socket");
    }

    type Run = (Vec<TmpUpperMessage<Heap>>, io::Result<()>, Vec<u64>);

    fn run(steps: Vec<Step>) -> Run {
        run_with(steps, false)
    }

    /// Runs `steps` and answers what was written, message by message, with how the run ended
    /// and what the adapter released, each get failing when `get_fails`.
    fn run_with(steps: Vec<Step>, get_fails: bool) -> Run {
        let observer = Arc::new(Observer::new(8));
        let mut executor = Executor::new(Sessions {
            released: Vec::new(),
            observer: Arc::clone(&observer),
            get_fails,
        });
        let mut script = Script {
            steps: steps.into(),
            observer: &observer,
            written: Vec::new(),
        };
        let ended = serve(&mut executor, &observer, &mut script);
        let mut frames = Frames::new();
        let mut written = io::Cursor::new(script.written);
        let mut messages = Vec::new();
        while let Some(frame) = frames.next(&mut written).ok().flatten() {
            let mut cursor = SceCursor::new(&frame);
            let upper = TmpUpper::decode(&mut cursor).expect("an upper message");
            assert_eq!(cursor.remaining(), 0);
            messages.push(upper.pdu.into_storage());
        }
        let released = std::mem::take(&mut executor.adapter().released);
        (messages, ended, released)
    }

    fn confirm_of(message: &TmpUpperMessage<Heap>) -> (u64, TmpResult) {
        let confirm = message.as_confirm().expect("a confirm");
        (confirm.sequence_number, confirm.result)
    }

    #[test]
    fn each_frame_is_answered_and_the_end_of_the_stream_takes_every_entity_back() {
        let (messages, ended, released) = run(vec![hello(), command(1, open())]);
        assert!(ended.is_ok());
        assert_eq!(messages.len(), 2);
        assert!(messages[0]
            .as_hello_reply()
            .expect("a hello-reply")
            .refusal
            .is_none());
        assert_eq!(confirm_of(&messages[1]), (1, TmpResult::Ok));
        assert_eq!(released, [1]);
    }

    #[test]
    fn what_the_queue_lost_after_a_hello_is_sent_and_before_it_is_not() {
        let (messages, ended, _) = run(vec![Step::Lose, hello(), Step::Lose]);
        assert!(ended.is_ok());
        assert_eq!(messages.len(), 2);
        assert!(messages[0].as_hello_reply().is_some());
        assert_eq!(messages[1].as_observations_lost().expect("lost").count, 1);
    }

    #[test]
    fn a_frame_with_a_number_that_is_no_message_is_answered_malformed() {
        let mut encoded = TmpLower {
            pdu: close_of_two().into_storage(),
        }
        .encode_to_vec()
        .expect("encode");
        let name = b"SESSION_CLOSE";
        let at = encoded
            .windows(name.len())
            .position(|window| window == name)
            .expect("the case is named");
        encoded[at] = b'T';
        let (messages, ended, released) = run(vec![
            hello(),
            command(1, open()),
            framed_bytes(&encoded),
            command(2, open()),
        ]);
        assert!(ended.is_ok());
        assert_eq!(confirm_of(&messages[2]), (2, TmpResult::Malformed));
        assert_eq!(confirm_of(&messages[3]), (2, TmpResult::Ok));
        assert_eq!(released, [2, 1]);
    }

    /// The command numbered 2 that closes the session of handle 1.
    fn close_of_two() -> Lower {
        TmpLowerMessage::Command(TmpMsgCommandPayload {
            sequence_number: 2,
            request: TmpRequest::SESSIONCLOSE(TmpReqSessionClosePayload { session: 1 }),
        })
    }

    #[test]
    fn a_frame_without_a_number_ends_the_connection_and_takes_every_entity_back() {
        let (messages, ended, released) = run(vec![
            hello(),
            command(1, open()),
            framed_bytes(&[0xff]),
            command(2, open()),
        ]);
        assert_eq!(ended.expect_err("ended").kind(), ErrorKind::InvalidData);
        assert_eq!(messages.len(), 2);
        assert_eq!(released, [1]);
    }

    #[test]
    fn a_query_of_no_queryable_is_released_and_not_indicated() {
        let query = Observation::Query {
            queryable: 9,
            query: 77,
            selector: text("a/b"),
            payload: None,
        };
        let (messages, ended, released) = run(vec![hello(), Step::Observe(query)]);
        assert!(ended.is_ok());
        assert_eq!(messages.len(), 1);
        assert_eq!(released, [77]);
    }

    #[test]
    fn a_get_that_ends_within_its_call_is_confirmed_and_then_ended_once() {
        let (messages, ended, released) =
            run(vec![hello(), command(1, open()), command(2, get(1))]);
        assert!(ended.is_ok());
        assert_eq!(messages.len(), 4);
        let made = messages[2].as_confirm().expect("a confirm");
        assert_eq!((made.result, made.handle), (TmpResult::Ok, Some(2)));
        let end = messages[3].as_indication().expect("an indication");
        assert_eq!(end.report.as_reply_end().map(|end| end.get), Some(2));
        assert_eq!(released, [2, 1]);
    }

    #[test]
    fn a_failed_get_whose_closure_ended_is_indicated_and_released_by_nothing() {
        let (messages, ended, released) =
            run_with(vec![hello(), command(1, open()), command(2, get(1))], true);
        assert!(ended.is_ok());
        assert_eq!(messages.len(), 3);
        assert_eq!(confirm_of(&messages[2]), (2, TmpResult::Failed));
        assert_eq!(released, [1]);
    }
}

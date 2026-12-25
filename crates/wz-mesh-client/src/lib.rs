// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The watching-zenoh client of SCE Mesh's Zenoh binding.
//!
//! The binding asks a client for four things and nothing else: subscribe to keys, subscribe to
//! presence, declare presence, put (`sce_rust_mesh::inbox::ZenohClient`). [`WzClient`] does them on
//! a session of watching-zenoh's Rust API, the crate named `zenoh` in this workspace, so its code
//! has the shape of the binding's upstream client (`sce_rust_mesh::zenoh`); the session runs on the
//! cooperative engine. Every decision the binding makes (the key layout, the order a machine is
//! set up in, what a presence change means) stays in `sce-rust-mesh`, which is what lets this
//! client and upstream's be held to one behaviour by the same kit (`sce_rust_mesh::conformance`).
//!
//! ## When the session ends
//!
//! A client is one session and does not reconnect by itself. Upstream's session does: a client
//! whose link closes dials its configured endpoints again until it is closed
//! (`zenoh/src/net/runtime/orchestrator.rs` @ `pub(super) fn closed_session(session: &RuntimeSession) {`),
//! and declares again what it held, behind the binding's back; the API here reads the same plan and
//! dials again too. So the client watches its session's transports
//! (`SessionInfo::transport_events_listener`), and the moment the one it holds closes, a thread of
//! its own closes the session and only then tells the binding ([`ZenohClient::on_session_end`]):
//! the notice is true, what the session held can call back no more, and what reconnects is a new
//! client from a new session (`sce_rust_mesh::reconnect`). Being told by the transport and not by
//! looking at it every so often, no loss is missed between two looks.
//!
//! A put that waited its whole room ends the session the same way: the session gives an
//! unresponsive peer up then, and the client closes at once rather than let a later put wait again
//! or reach a link made again behind it.

#[cfg(test)]
use wz_test_panics as _;

use std::sync::mpsc as std_mpsc;
use std::sync::{Mutex, PoisonError};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use sce_rust_mesh::inbox::{ClientError, Held, PresenceKind, PutError, ZenohClient};
use wz_host_sync::ThreadRole;
use zenoh::qos::CongestionControl;
use zenoh::sample::SampleKind;
use zenoh::session::{TransportEvent, TransportEventsListener};
use zenoh::{Config, Session, Wait};

/// What every call after the session ended says.
const SESSION_ENDED: &str = "the session to the router has ended";

/// What the notice says when the session's link to its router closed.
const LINK_CLOSED: &str = "the link to the router closed";

/// The key of the room a blocking put waits for before the session gives the peer up.
const WAIT_BEFORE_CLOSE: &str =
    "transport/link/tx/queue/congestion_control/block/wait_before_close";

/// What the binding hands over to hear the session end: the client's own words for why.
type EndCallback = Box<dyn FnOnce(String) + Send>;

/// What the thread that watches the session is told.
enum Watch {
    /// The session lost its link, for the reason given: close it and tell the binding.
    Lost(String),
    /// Tell `on_end` once the session has ended.
    Notice {
        on_end: EndCallback,
        reply: std_mpsc::SyncSender<Result<(), ClientError>>,
    },
    /// The client is dropped: end without a notice.
    Stop,
}

/// A client session on a watching-zenoh node, behind the trait SCE Mesh's Zenoh binding asks for.
pub struct WzClient {
    // Declared before the session: the listener is undeclared and the thread stopped before the
    // session closes, so a client that is dropped is not told its own close.
    listener: Option<TransportEventsListener<()>>,
    watch: std_mpsc::Sender<Watch>,
    thread: Option<JoinHandle<()>>,
    /// How long a blocking put waits for room before the session gives the peer up.
    room: Duration,
    session: Session,
}

/// The configuration of a client that connects to `endpoints` (`tcp/<host>:<port>`) and nothing
/// else: no multicast scouting, so the machine joins the network it was told to and not one it
/// happened upon.
fn client_config(endpoints: &[&str]) -> Result<Config, ClientError> {
    let mut config = Config::default();
    let list = format!(
        "[{}]",
        endpoints
            .iter()
            .map(|endpoint| format!("\"{endpoint}\""))
            .collect::<Vec<_>>()
            .join(",")
    );
    for (key, value) in [
        ("mode", "\"client\"".to_string()),
        ("connect/endpoints", list),
        ("scouting/multicast/enabled", "false".to_string()),
    ] {
        config
            .insert_json5(key, &value)
            .map_err(|e| ClientError::new(format!("{key}: {e}")))?;
    }
    Ok(config)
}

/// The room a blocking put of a session opened from `config` waits for, as the configuration
/// states it in microseconds.
fn room_of(config: &Config) -> Result<Duration, ClientError> {
    let stated = config
        .get_json(WAIT_BEFORE_CLOSE)
        .map_err(|e| ClientError::new(format!("{WAIT_BEFORE_CLOSE}: {e}")))?;
    stated
        .trim()
        .parse::<u64>()
        .map(Duration::from_micros)
        .map_err(|e| ClientError::new(format!("{WAIT_BEFORE_CLOSE}: {stated}: {e}")))
}

impl WzClient {
    /// Open a session to the first of `endpoints` (`tcp/<host>:<port>`) that answers, and return
    /// once it is established. The session is a client's: it announces itself as one, with a fresh
    /// random identity of its own, and an endpoint that does not answer fails the open, as a
    /// client's default `connect/timeout_ms` and `connect/exit_on_failure` say.
    pub fn connect(endpoints: &[&str]) -> Result<WzClient, ClientError> {
        if endpoints.is_empty() {
            return Err(ClientError::new("no endpoint to connect to"));
        }
        let config = client_config(endpoints)?;
        let room = room_of(&config)?;
        let session = zenoh::open(config).wait().map_err(|e| {
            ClientError::new(format!(
                "no endpoint opened ({}): {e}",
                endpoints.join(", ")
            ))
        })?;
        let (watch, events) = std_mpsc::channel();
        let lost = watch.clone();
        let listener = session
            .info()
            .transport_events_listener()
            .callback(move |event: TransportEvent| {
                if event.kind() == SampleKind::Delete {
                    let _ = lost.send(Watch::Lost(LINK_CLOSED.to_string()));
                }
            })
            .wait()
            .map_err(|e| ClientError::new(format!("the session's links cannot be watched: {e}")))?;
        let watched = session.clone();
        static WATCH: ThreadRole = ThreadRole::new("zext-mesh");
        let thread = WATCH
            .builder()
            .spawn(move || watch_session(watched, events))
            .map_err(|e| ClientError::new(format!("the session thread did not start: {e}")))?;
        let client = WzClient {
            listener: Some(listener),
            watch,
            thread: Some(thread),
            room,
            session,
        };
        // A link that closed before the listener was declared was told to nobody: a session that
        // holds no node now has lost it.
        if !holds_a_node(&client.session) {
            let _ = client.watch.send(Watch::Lost(LINK_CLOSED.to_string()));
        }
        Ok(client)
    }
}

/// Whether `session` is connected to a node: the router it dialled, or a peer it was pointed at.
fn holds_a_node(session: &Session) -> bool {
    let info = session.info();
    info.routers_zid().wait().next().is_some() || info.peers_zid().wait().next().is_some()
}

/// The thread that watches `session`: it closes the session once it is lost and tells the notice
/// the binding asked for, then ends; or it ends when the client is dropped.
fn watch_session(session: Session, events: std_mpsc::Receiver<Watch>) {
    let mut notice: Option<EndCallback> = None;
    while let Ok(event) = events.recv() {
        match event {
            Watch::Notice { on_end, reply } => {
                let _ = reply.send(if notice.is_some() {
                    Err(ClientError::new(
                        "the end of this session is already being watched",
                    ))
                } else {
                    notice = Some(on_end);
                    Ok(())
                });
            }
            Watch::Lost(words) => {
                // Closed before the binding is told, so nothing the session held calls back after
                // the notice and no link is made again behind it.
                let _ = session.close().wait();
                if let Some(on_end) = notice.take() {
                    on_end(words);
                }
                return;
            }
            Watch::Stop => return,
        }
    }
}

impl Drop for WzClient {
    fn drop(&mut self) {
        drop(self.listener.take());
        let _ = self.watch.send(Watch::Stop);
        if let Some(thread) = self.thread.take() {
            // A notice that drops the client runs on the watching thread, which cannot wait for
            // itself to finish; it is on its way out already.
            if thread.thread().id() != std::thread::current().id() {
                let _ = thread.join();
            }
        }
        // The session ends on the wire at once, so the router ends this machine's presence now
        // and not when a lease runs out.
        let _ = self.session.close().wait();
    }
}

impl ZenohClient for WzClient {
    fn subscribe<F>(&mut self, filter: &str, on_sample: F) -> Result<Held, ClientError>
    where
        F: FnMut(&str, &[u8]) + Send + 'static,
    {
        // The API's callback is shared and called through `&self`; the trait's is called one at a
        // time, so the lock is what turns one into the other.
        let on_sample = Mutex::new(on_sample);
        let subscriber = self
            .session
            .declare_subscriber(filter.to_string())
            .callback(move |sample| {
                // The binding's inbox carries puts: a delete under it is not an envelope.
                if sample.kind() != SampleKind::Put {
                    return;
                }
                let payload = sample.payload().to_bytes();
                let mut guard = on_sample.lock().unwrap_or_else(PoisonError::into_inner);
                (*guard)(sample.key_expr().as_str(), &payload[..]);
            })
            .wait()
            .map_err(|e| self.refused(e))?;
        Ok(Box::new(subscriber))
    }

    fn subscribe_presence<F>(
        &mut self,
        filter: &str,
        history: bool,
        on_change: F,
    ) -> Result<Held, ClientError>
    where
        F: FnMut(&str, PresenceKind) + Send + 'static,
    {
        let on_change = Mutex::new(on_change);
        let subscriber = self
            .session
            .liveliness()
            .declare_subscriber(filter.to_string())
            .history(history)
            .callback(move |sample| {
                let kind = match sample.kind() {
                    SampleKind::Put => PresenceKind::Put,
                    SampleKind::Delete => PresenceKind::Delete,
                };
                let mut guard = on_change.lock().unwrap_or_else(PoisonError::into_inner);
                (*guard)(sample.key_expr().as_str(), kind);
            })
            .wait()
            .map_err(|e| self.refused(e))?;
        Ok(Box::new(subscriber))
    }

    fn declare_presence(&mut self, key: &str) -> Result<Held, ClientError> {
        let token = self
            .session
            .liveliness()
            .declare_token(key.to_string())
            .wait()
            .map_err(|e| self.refused(e))?;
        Ok(Box::new(token))
    }

    fn put(&mut self, key: &str, payload: &[u8]) -> Result<(), PutError> {
        if self.session.is_closed() {
            return Err(PutError::terminal(SESSION_ENDED));
        }
        // Block, not drop: the binding counts an envelope as the unit of delivery, and one the
        // network dropped without telling it is one the core would wait for (SCE_MESH.md
        // section 20.2).
        let began = Instant::now();
        let published = self
            .session
            .put(key.to_string(), payload.to_vec())
            .congestion_control(CongestionControl::Block)
            .wait()
            .map_err(|e| e.to_string());
        let judged = judge_put(
            published,
            began.elapsed(),
            self.room,
            self.session.is_closed(),
        );
        if let Err(refused) = &judged {
            if refused.retryable && began.elapsed() >= self.room {
                self.end(refused.message.clone());
            }
        }
        judged
    }

    fn on_session_end<F>(&mut self, on_end: F) -> Result<(), ClientError>
    where
        F: FnOnce(String) + Send + 'static,
    {
        let (reply, answer) = std_mpsc::sync_channel(1);
        // A session that ended before this was asked has no thread to answer: that is an error,
        // and the binding fails its open on it, which is the same as the end being told.
        self.watch
            .send(Watch::Notice {
                on_end: Box::new(on_end),
                reply,
            })
            .map_err(|_| ClientError::new(SESSION_ENDED))?;
        answer.recv().map_err(|_| ClientError::new(SESSION_ENDED))?
    }
}

impl WzClient {
    /// What a refused declaration says: that the session ended, where it has.
    fn refused(&self, error: impl core::fmt::Display) -> ClientError {
        if self.session.is_closed() {
            ClientError::new(SESSION_ENDED)
        } else {
            ClientError::new(error)
        }
    }

    /// End the session for `words`: closed here at once, so the next call finds it closed, and
    /// told to the watching thread, which tells the binding.
    fn end(&self, words: String) {
        let _ = self.session.close().wait();
        let _ = self.watch.send(Watch::Lost(words));
    }
}

/// What a put's answer means to the binding. A blocking put that waited its full `room` for space
/// on the link answers `Ok`, as upstream's does, the session giving the peer up being the
/// session's to do; the binding asks that a put that could not be placed is not reported as sent
/// (SCE_MESH.md section 20.2), so a put that waited that long is refused here, retryably: the same
/// bytes can be sent once there is a session again. A refusal on a session that has ended is
/// terminal; any other the same bytes may get past.
fn judge_put(
    published: Result<(), String>,
    waited: Duration,
    room: Duration,
    closed: bool,
) -> Result<(), PutError> {
    match published {
        Ok(()) if waited >= room => Err(PutError::retryable(format!(
            "no room on the link within {waited:?}: the session closes as unresponsive"
        ))),
        Ok(()) => Ok(()),
        Err(_) if closed => Err(PutError::terminal(SESSION_ENDED)),
        Err(error) => Err(PutError::retryable(error)),
    }
}

#[cfg(test)]
mod tests;

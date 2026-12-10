// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The graph of the differential tests of the cooperative engine: see `Cargo.toml`. What is
//! compared is in `tests/`.
//!
//! The harness the scenarios of more than one node share: a session of either crate behind one
//! trait ([`Node`]), made by [`node!`] for each crate, so a scenario names a crate and never its
//! types, and its transcript says what each node was handed in words that do not name the crates.

use std::{
    net::{Ipv4Addr, TcpListener},
    sync::mpsc::Receiver,
    time::{Duration, Instant},
};

/// How long one exchange is waited for: the declarations of the other sessions cross the links
/// first, so a put or a get is made again until it is handed over. A guard against a hang, by
/// which no outcome is judged.
pub const WAIT: Duration = Duration::from_secs(10);

/// How long a liveliness get is left to answer before the asker's own query ends it.
pub const LIVELINESS_GET: Duration = Duration::from_secs(1);

/// The crate a node of a scenario is of.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Crate {
    Up,
    Wz,
}

/// Both crates, upstream's first.
pub const CRATES: [Crate; 2] = [Crate::Up, Crate::Wz];

/// A session of one of the two crates, as the scenarios drive it.
pub trait Node {
    /// The number of routers the session counts.
    fn routers(&self) -> usize;
    /// The number of peers the session counts.
    fn peers(&self) -> usize;
    /// Subscribe to `key`, and the payload of each sample.
    fn subscribe(&mut self, key: &str) -> Receiver<Vec<u8>>;
    /// Put `body` on `key`.
    fn put(&self, key: &str, body: &[u8]);
    /// Answer the queries on `key` with `reply`, and the value of each query (empty for none).
    fn answer(&mut self, key: &str, reply: &[u8]) -> Receiver<Vec<u8>>;
    /// Ask `key` with `value`, and the payload of the first reply if one comes within half a
    /// second.
    fn get(&self, key: &str, value: &[u8]) -> Option<Vec<u8>>;
    /// Watch the liveliness tokens on `key`, told of those alive when it is declared:
    /// `put <key>` or `delete <key>` for each change told.
    fn watch_liveliness(&mut self, key: &str) -> Receiver<String>;
    /// Declare a liveliness token on `key`, held until it is undeclared or the session closes.
    fn declare_token(&mut self, key: &str);
    /// Undeclare the token `declare_token` declared.
    fn undeclare_token(&mut self);
    /// The keys of the tokens a liveliness get on `key` finds, sorted, or `None` when the get
    /// did not end within three of its timeouts.
    fn liveliness_get(&self, key: &str) -> Option<Vec<String>>;
    /// Close the session.
    fn close(self: Box<Self>);
}

/// The configuration of a node of `mode` that listens on `listen`, dials `connect` and finds
/// nobody by multicast scouting. Gossip is left as zenoh's default has it: a peer learns from the
/// nodes it is linked to where the other peers listen and dials them, which is how two upstream
/// peers that dial one router come to hand each other anything (a router between peers of the
/// default `routing/peer/mode` forwards nothing from one to the other).
pub fn config(mode: &str, listen: &[&str], connect: &[&str]) -> String {
    let quoted = |endpoints: &[&str]| {
        endpoints
            .iter()
            .map(|endpoint| format!("{endpoint:?}"))
            .collect::<Vec<_>>()
            .join(", ")
    };
    format!(
        r#"{{ mode: "{mode}",
              listen: {{ endpoints: [{}] }},
              connect: {{ endpoints: [{}] }},
              scouting: {{ multicast: {{ enabled: false }} }} }}"#,
        quoted(listen),
        quoted(connect)
    )
}

/// The sessions of each crate, made by [`node!`] in the test that names them.
pub type Open = fn(&str) -> Result<Box<dyn Node>, String>;

/// A node of `of` opened from `config`, with `up` and `wz` the two crates' openers, or the
/// error its open was refused with.
pub fn open(of: Crate, up: Open, wz: Open, config: &str) -> Result<Box<dyn Node>, String> {
    match of {
        Crate::Up => up(config),
        Crate::Wz => wz(config),
    }
}

/// A TCP endpoint of the loopback nothing listens on, that the kernel never picks for a socket
/// that binds port 0, and that no call gives twice within the process; `base` keeps the ports of
/// one test binary apart from another's (see `../differential/tests/zenoh_api_session.rs`).
pub fn free_endpoint(base: u16) -> String {
    use std::sync::atomic::{AtomicU16, Ordering};
    static NEXT: AtomicU16 = AtomicU16::new(0);
    loop {
        let offset = NEXT.fetch_add(1, Ordering::Relaxed);
        let port = base + ((std::process::id() % 2_000) as u16 + offset) % 4_000;
        if TcpListener::bind((Ipv4Addr::LOCALHOST, port)).is_ok() {
            return format!("tcp/127.0.0.1:{port}");
        }
    }
}

/// Whether `holds` holds within `within`, asked every twentieth of a second.
pub fn within(within: Duration, holds: impl Fn() -> bool) -> bool {
    let deadline = Instant::now() + within;
    loop {
        if holds() {
            return true;
        }
        if Instant::now() > deadline {
            return false;
        }
        std::thread::sleep(Duration::from_millis(50));
    }
}

/// `act` again every tenth of a second until `told` is handed something within [`WAIT`], and
/// what it was first handed.
pub fn until_told<T>(mut act: impl FnMut(), told: &Receiver<T>) -> Option<T> {
    let deadline = Instant::now() + WAIT;
    while Instant::now() < deadline {
        act();
        if let Ok(seen) = told.recv_timeout(Duration::from_millis(100)) {
            return Some(seen);
        }
    }
    None
}

/// What `seen` is of `sent`.
pub fn handed(seen: Option<Vec<u8>>, sent: &[u8]) -> String {
    match seen {
        None => "never handed over".to_owned(),
        Some(bytes) if bytes == sent => "handed over".to_owned(),
        Some(bytes) => format!("{} other bytes", bytes.len()),
    }
}

/// What a watcher is told next within `wait`.
pub fn next_told(told: &Receiver<String>, wait: Duration) -> String {
    told.recv_timeout(wait)
        .unwrap_or_else(|_| "nothing".to_owned())
}

/// What a liveliness get finds.
pub fn found(keys: Option<Vec<String>>) -> String {
    match keys {
        None => "a get that never ended".to_owned(),
        Some(keys) if keys.is_empty() => "nothing".to_owned(),
        Some(keys) => keys.join(", "),
    }
}

/// What a put `from` makes on `key` hands a subscriber `to` declares on it.
pub fn put_line(from: &dyn Node, to: &mut dyn Node, key: &str) -> String {
    let body: Vec<u8> = (0..64u8).collect();
    let told = to.subscribe(key);
    handed(until_told(|| from.put(key, &body), &told), &body)
}

/// What a get `from` makes on `key` with a value hands a queryable `to` declares on it, and
/// what its reply hands the get: two lines, the value's and the reply's.
pub fn get_lines(from: &dyn Node, to: &mut dyn Node, key: &str) -> [String; 2] {
    let value: Vec<u8> = (0..64u8).collect();
    let reply: Vec<u8> = (64..128u8).collect();
    let values = to.answer(key, &reply);
    let mut replied = None;
    let seen = until_told(
        || {
            if replied.is_none() {
                replied = from.get(key, &value);
            }
        },
        &values,
    );
    let deadline = Instant::now() + WAIT;
    while replied.is_none() && Instant::now() < deadline {
        replied = from.get(key, &value);
    }
    [handed(seen, &value), handed(replied, &reply)]
}

/// The session of one crate behind [`Node`]: `node!(up, up_zenoh)` makes a module `up` whose
/// `open` is an [`Open`] over the crate `up_zenoh`.
#[macro_export]
macro_rules! node {
    ($name:ident, $z:ident) => {
        mod $name {
            use std::sync::{mpsc, Mutex};
            use std::time::Duration;

            use $z::{liveliness::LivelinessToken, sample::SampleKind, Config, Session, Wait};

            struct Opened {
                session: Session,
                /// The subscribers and queryables the scenario declared, held to its end.
                held: Vec<Box<dyn std::any::Any>>,
                token: Option<LivelinessToken>,
            }

            /// A session opened from `config`, or the error its open was refused with.
            pub fn open(config: &str) -> Result<Box<dyn $crate::Node>, String> {
                let config = Config::from_json5(config).map_err(|e| e.to_string())?;
                let session = $z::open(config).wait().map_err(|e| e.to_string())?;
                Ok(Box::new(Opened {
                    session,
                    held: Vec::new(),
                    token: None,
                }))
            }

            fn sender<T: Send + 'static>() -> (Mutex<mpsc::Sender<T>>, mpsc::Receiver<T>) {
                let (sender, told) = mpsc::channel();
                (Mutex::new(sender), told)
            }

            impl $crate::Node for Opened {
                fn routers(&self) -> usize {
                    self.session.info().routers_zid().wait().count()
                }

                fn peers(&self) -> usize {
                    self.session.info().peers_zid().wait().count()
                }

                fn subscribe(&mut self, key: &str) -> mpsc::Receiver<Vec<u8>> {
                    let (sender, told) = sender();
                    let subscriber = self
                        .session
                        .declare_subscriber(key)
                        .callback(move |sample| {
                            let _ = sender
                                .lock()
                                .unwrap_or_else(|e| e.into_inner())
                                .send(sample.payload().to_bytes().into_owned());
                        })
                        .wait()
                        .expect("declares");
                    self.held.push(Box::new(subscriber));
                    told
                }

                fn put(&self, key: &str, body: &[u8]) {
                    self.session.put(key, body.to_vec()).wait().expect("puts");
                }

                fn answer(&mut self, key: &str, reply: &[u8]) -> mpsc::Receiver<Vec<u8>> {
                    let (sender, told) = sender();
                    let (reply, reply_key) = (reply.to_vec(), key.to_owned());
                    let queryable = self
                        .session
                        .declare_queryable(key)
                        .callback(move |query| {
                            let value = query
                                .payload()
                                .map_or_else(Vec::new, |value| value.to_bytes().into_owned());
                            let _ = sender.lock().unwrap_or_else(|e| e.into_inner()).send(value);
                            // A reply that is refused is seen as a get that is never answered.
                            let _ = query.reply(reply_key.as_str(), reply.clone()).wait();
                        })
                        .wait()
                        .expect("declares");
                    self.held.push(Box::new(queryable));
                    told
                }

                fn get(&self, key: &str, value: &[u8]) -> Option<Vec<u8>> {
                    let replies = self
                        .session
                        .get(key)
                        .payload(value.to_vec())
                        .wait()
                        .expect("asks");
                    let reply = replies
                        .recv_timeout(Duration::from_millis(500))
                        .ok()
                        .flatten()?;
                    reply
                        .result()
                        .ok()
                        .map(|sample| sample.payload().to_bytes().into_owned())
                }

                fn watch_liveliness(&mut self, key: &str) -> mpsc::Receiver<String> {
                    let (sender, told) = sender();
                    let subscriber = self
                        .session
                        .liveliness()
                        .declare_subscriber(key)
                        .history(true)
                        .callback(move |sample| {
                            let kind = match sample.kind() {
                                SampleKind::Put => "put",
                                SampleKind::Delete => "delete",
                            };
                            let _ = sender
                                .lock()
                                .unwrap_or_else(|e| e.into_inner())
                                .send(format!("{kind} {}", sample.key_expr()));
                        })
                        .wait()
                        .expect("declares");
                    self.held.push(Box::new(subscriber));
                    told
                }

                fn declare_token(&mut self, key: &str) {
                    self.token = Some(
                        self.session
                            .liveliness()
                            .declare_token(key)
                            .wait()
                            .expect("declares"),
                    );
                }

                fn undeclare_token(&mut self) {
                    if let Some(token) = self.token.take() {
                        token.undeclare().wait().expect("undeclares");
                    }
                }

                fn liveliness_get(&self, key: &str) -> Option<Vec<String>> {
                    let replies = self
                        .session
                        .liveliness()
                        .get(key)
                        .timeout($crate::LIVELINESS_GET)
                        .wait()
                        .expect("asks");
                    let mut found = Vec::new();
                    loop {
                        match replies.recv_timeout($crate::LIVELINESS_GET * 3) {
                            Ok(Some(reply)) => found.push(match reply.result() {
                                Ok(sample) => sample.key_expr().to_string(),
                                Err(_) => "an error reply".to_owned(),
                            }),
                            Ok(None) => return None,
                            Err(_) => break,
                        }
                    }
                    found.sort();
                    Some(found)
                }

                fn close(self: Box<Self>) {
                    let Opened {
                        session,
                        held,
                        token,
                    } = *self;
                    session.close().wait().expect("closes");
                    drop(token);
                    drop(held);
                }
            }
        }
    };
}

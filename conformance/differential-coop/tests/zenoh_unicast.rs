// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! `zenoh`, two peers over a TCP link on the cooperative engine: sessions of upstream's crate
//! (`up_zenoh`) and of wz's on the cooperative engine (`wz_zenoh`) in one process, one listening
//! and one dialling it on the loopback, for every pair of crates in both places, and what each is
//! handed compared with what two upstream peers hand each other.
//!
//! * The link and the three exchanges, each way: each peer counts the other once, as a unicast
//!   transport; a put reaches the other's subscriber; the value of a get reaches the other's
//!   queryable; and that queryable's reply reaches the get.
//! * A liveliness token, held by the listener and then by the dialler and watched by the other:
//!   the watcher's liveliness subscriber is told it comes and goes, and a liveliness get finds it
//!   while it is held and nothing once it is undeclared, as upstream's do; a token declared again
//!   goes with the session that held it when that session closes.
//!
//! Each transcript is said in words that do not name the crates, so a line of the cooperative
//! engine's that differs from upstream's is a difference of behaviour, named by the line.
//!
//! The scenarios wait on declarations crossing the link, so the tests of this binary take one lock.

#![cfg(target_os = "linux")]

use std::{
    net::{Ipv4Addr, TcpListener},
    sync::{mpsc::Receiver, Mutex, MutexGuard},
    time::{Duration, Instant},
};

static LOCK: Mutex<()> = Mutex::new(());

fn serial() -> MutexGuard<'static, ()> {
    LOCK.lock().unwrap_or_else(|e| e.into_inner())
}

/// How long one exchange is waited for: the declarations of the other session cross the link
/// first, so a put or a get is made again until it is handed over. A guard against a hang, by
/// which no outcome is judged.
const WAIT: Duration = Duration::from_secs(10);

/// How long a liveliness get is left to answer before the asker's own query ends it.
const LIVELINESS_GET: Duration = Duration::from_secs(1);

/// A session of one of the two crates, as the scenarios drive it.
trait Peer {
    /// The session's own id, as the crate writes it.
    fn zid(&self) -> String;
    /// For each transport the session holds to the session `zid` names, whether it is a multicast
    /// one, in the order the session lists them.
    fn transports_to(&self, zid: &str) -> Vec<bool>;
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
    /// Watch the liveliness tokens on `key`: `put <key>` or `delete <key>` for each change told.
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

macro_rules! peer {
    ($name:ident, $z:ident) => {
        mod $name {
            use std::sync::{mpsc, Mutex};
            use std::time::Duration;

            use $z::{liveliness::LivelinessToken, sample::SampleKind, Config, Session, Wait};

            pub struct Node {
                session: Session,
                /// The subscribers and queryables the scenario declared, held to its end.
                held: Vec<Box<dyn std::any::Any>>,
                token: Option<LivelinessToken>,
            }

            /// A peer that listens on `listen` and dials `connect`, and scouts for nobody.
            pub fn open(listen: Option<&str>, connect: Option<&str>) -> Node {
                let endpoints = |endpoint: Option<&str>| match endpoint {
                    Some(endpoint) => format!(r#"["{endpoint}"]"#),
                    None => "[]".to_owned(),
                };
                let config = Config::from_json5(&format!(
                    r#"{{ mode: "peer",
                          listen: {{ endpoints: {} }},
                          connect: {{ endpoints: {} }},
                          scouting: {{ multicast: {{ enabled: false }} }} }}"#,
                    endpoints(listen),
                    endpoints(connect)
                ))
                .expect("a configuration zenoh reads");
                Node {
                    session: $z::open(config).wait().expect("opens"),
                    held: Vec::new(),
                    token: None,
                }
            }

            fn sender<T: Send + 'static>() -> (Mutex<mpsc::Sender<T>>, mpsc::Receiver<T>) {
                let (sender, told) = mpsc::channel();
                (Mutex::new(sender), told)
            }

            impl super::Peer for Node {
                fn zid(&self) -> String {
                    self.session.zid().to_string()
                }

                fn transports_to(&self, zid: &str) -> Vec<bool> {
                    self.session
                        .info()
                        .transports()
                        .wait()
                        .filter(|transport| transport.zid().to_string() == zid)
                        .map(|transport| transport.is_multicast())
                        .collect()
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
                        .timeout(super::LIVELINESS_GET)
                        .wait()
                        .expect("asks");
                    let mut found = Vec::new();
                    loop {
                        match replies.recv_timeout(super::LIVELINESS_GET * 3) {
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
                    let Node {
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

peer!(up, up_zenoh);
peer!(wz, wz_zenoh);

/// The crate a session of the scenario is of.
#[derive(Clone, Copy, Debug)]
enum Crate {
    Up,
    Wz,
}

/// Every pair of crates, the listener first.
const PAIRS: [(Crate, Crate); 4] = [
    (Crate::Up, Crate::Up),
    (Crate::Up, Crate::Wz),
    (Crate::Wz, Crate::Up),
    (Crate::Wz, Crate::Wz),
];

/// A TCP port of the loopback nothing listens on, that the kernel never picks for a socket that
/// binds port 0, and that no call of this function gives twice (see
/// `../differential/tests/zenoh_api_session.rs`).
fn free_port() -> u16 {
    use std::sync::atomic::{AtomicU16, Ordering};
    static NEXT: AtomicU16 = AtomicU16::new(0);
    loop {
        let offset = NEXT.fetch_add(1, Ordering::Relaxed);
        let port = 51_000 + ((std::process::id() % 4_000) as u16 + offset) % 9_000;
        if TcpListener::bind((Ipv4Addr::LOCALHOST, port)).is_ok() {
            return port;
        }
    }
}

/// A peer of `listener` that listens on the loopback and a peer of `dialler` that dials it, once
/// each counts a peer; a guard of [`WAIT`] against a pair that never links, which the transcript
/// then says.
fn linked(listener: Crate, dialler: Crate) -> (Box<dyn Peer>, Box<dyn Peer>) {
    let endpoint = format!("tcp/127.0.0.1:{}", free_port());
    let open = |of: Crate, listen: Option<&str>, connect: Option<&str>| -> Box<dyn Peer> {
        match of {
            Crate::Up => Box::new(up::open(listen, connect)),
            Crate::Wz => Box::new(wz::open(listen, connect)),
        }
    };
    let listening = open(listener, Some(&endpoint), None);
    let dialling = open(dialler, None, Some(&endpoint));
    within(WAIT, || listening.peers() > 0 && dialling.peers() > 0);
    (listening, dialling)
}

/// Whether `holds` holds within `within`, asked every twentieth of a second.
fn within(within: Duration, holds: impl Fn() -> bool) -> bool {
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

/// `act` again every tenth of a second until `told` is handed something, and what it was first
/// handed.
fn until_told<T>(mut act: impl FnMut(), told: &Receiver<T>) -> Option<T> {
    let deadline = Instant::now() + WAIT;
    while Instant::now() < deadline {
        act();
        if let Ok(seen) = told.recv_timeout(Duration::from_millis(100)) {
            return Some(seen);
        }
    }
    None
}

/// What `seen` is of `sent`, in words that do not name the crates.
fn handed(seen: Option<Vec<u8>>, sent: &[u8]) -> String {
    match seen {
        None => "never handed over".to_owned(),
        Some(bytes) if bytes == sent => "handed over".to_owned(),
        Some(bytes) => format!("{} other bytes", bytes.len()),
    }
}

/// The transports a session holds to another, in words that do not name the crates.
fn described(transports: &[bool]) -> String {
    if transports.is_empty() {
        return "no transport".to_owned();
    }
    transports
        .iter()
        .map(|&multicast| if multicast { "multicast" } else { "unicast" })
        .collect::<Vec<_>>()
        .join(", ")
}

/// A listener of `listener` and a dialler of `dialler`, linked; what each holds of the other,
/// and, each way, what a put, the value of a get and its reply were handed.
fn exchanges(listener: Crate, dialler: Crate, tag: &str) -> Vec<String> {
    let (mut listening, mut dialling) = linked(listener, dialler);
    let mut out = Vec::new();
    for (name, holder, held) in [
        ("listener", &listening, &dialling),
        ("dialler", &dialling, &listening),
    ] {
        out.push(format!(
            "the {name} counts {} peers and holds to the other: {}",
            holder.peers(),
            described(&holder.transports_to(&held.zid()))
        ));
    }
    for (way, from_listener) in [
        ("listener to dialler", true),
        ("dialler to listener", false),
    ] {
        let (sender, receiver) = if from_listener {
            (&mut listening, &mut dialling)
        } else {
            (&mut dialling, &mut listening)
        };
        let key = |what: &str| format!("diff/coop/{tag}/{}/{what}", u8::from(from_listener));
        let body: Vec<u8> = (0..64u8).collect();

        let put = key("put");
        let told = receiver.subscribe(&put);
        let seen = until_told(|| sender.put(&put, &body), &told);
        out.push(format!("{way}, a put: {}", handed(seen, &body)));

        let asked = key("query");
        let reply: Vec<u8> = (64..128u8).collect();
        let values = receiver.answer(&asked, &reply);
        let mut replied = None;
        let value = until_told(
            || {
                if replied.is_none() {
                    replied = sender.get(&asked, &body);
                }
            },
            &values,
        );
        out.push(format!(
            "{way}, the value of a get: {}",
            handed(value, &body)
        ));
        if replied.is_none() {
            let deadline = Instant::now() + WAIT;
            while replied.is_none() && Instant::now() < deadline {
                replied = sender.get(&asked, &body);
            }
        }
        out.push(format!(
            "{way}, the reply to the get: {}",
            handed(replied, &reply)
        ));
    }
    for session in [listening, dialling] {
        session.close();
    }
    out
}

/// What two upstream peers do: the reference every pair of crates is held to.
const EXCHANGES: [&str; 8] = [
    "the listener counts 1 peers and holds to the other: unicast",
    "the dialler counts 1 peers and holds to the other: unicast",
    "listener to dialler, a put: handed over",
    "listener to dialler, the value of a get: handed over",
    "listener to dialler, the reply to the get: handed over",
    "dialler to listener, a put: handed over",
    "dialler to listener, the value of a get: handed over",
    "dialler to listener, the reply to the get: handed over",
];

#[test]
fn two_peers_put_ask_and_answer_each_way_as_two_upstream_peers_do() {
    let _g = serial();
    let reference = exchanges(Crate::Up, Crate::Up, "up-up");
    assert_eq!(reference, EXCHANGES, "two upstream peers over a link");
    for (listener, dialler) in &PAIRS[1..] {
        let tag = format!("{listener:?}-{dialler:?}").to_lowercase();
        assert_eq!(
            exchanges(*listener, *dialler, &tag),
            reference,
            "{listener:?} listening, {dialler:?} dialling"
        );
    }
}

/// What a watcher is told next within [`WAIT`], in words that do not name the crates.
fn next_told(told: &Receiver<String>) -> String {
    told.recv_timeout(WAIT)
        .unwrap_or_else(|_| "nothing".to_owned())
}

/// What a liveliness get finds, in words that do not name the crates.
fn found(keys: Option<Vec<String>>) -> String {
    match keys {
        None => "a get that never ended".to_owned(),
        Some(keys) if keys.is_empty() => "nothing".to_owned(),
        Some(keys) => keys.join(", "),
    }
}

/// A listener of `listener` and a dialler of `dialler`, linked, one holding a liveliness token
/// (the listener when `listener_holds`) and the other watching it: what the watcher is told and
/// finds as the token is declared, undeclared, declared again and taken away by the close of the
/// session that held it.
fn token(listener: Crate, dialler: Crate, listener_holds: bool, tag: &str) -> Vec<String> {
    let (listening, dialling) = linked(listener, dialler);
    let (mut holder, mut watcher) = if listener_holds {
        (listening, dialling)
    } else {
        (dialling, listening)
    };
    let key = format!("diff/coop/{tag}/token");
    let told = watcher.watch_liveliness(&key);
    let said = |line: String| line.replace(&key, "the token");
    let mut out = Vec::new();
    holder.declare_token(&key);
    out.push(said(format!("declared, told: {}", next_told(&told))));
    out.push(said(format!(
        "declared, a get finds: {}",
        found(watcher.liveliness_get(&key))
    )));
    holder.undeclare_token();
    out.push(said(format!("undeclared, told: {}", next_told(&told))));
    out.push(said(format!(
        "undeclared, a get finds: {}",
        found(watcher.liveliness_get(&key))
    )));
    holder.declare_token(&key);
    out.push(said(format!("declared again, told: {}", next_told(&told))));
    holder.close();
    out.push(said(format!(
        "its session closed, told: {}",
        next_told(&told)
    )));
    out.push(said(format!(
        "its session closed, a get finds: {}",
        found(watcher.liveliness_get(&key))
    )));
    watcher.close();
    out
}

/// What an upstream peer is told of an upstream peer's token: the reference each pair of crates
/// is held to, whichever side holds it.
const TOKEN: [&str; 7] = [
    "declared, told: put the token",
    "declared, a get finds: the token",
    "undeclared, told: delete the token",
    "undeclared, a get finds: nothing",
    "declared again, told: put the token",
    "its session closed, told: delete the token",
    "its session closed, a get finds: nothing",
];

#[test]
fn a_liveliness_token_comes_and_goes_across_a_link_as_between_two_upstream_peers() {
    let _g = serial();
    for (listener_holds, holds) in [(true, "listener"), (false, "dialler")] {
        let reference = token(
            Crate::Up,
            Crate::Up,
            listener_holds,
            &format!("up-up-{holds}"),
        );
        assert_eq!(
            reference, TOKEN,
            "two upstream peers over a link, the {holds} holding the token"
        );
        for (listener, dialler) in &PAIRS[1..] {
            let tag = format!("{listener:?}-{dialler:?}-{holds}").to_lowercase();
            assert_eq!(
                token(*listener, *dialler, listener_holds, &tag),
                reference,
                "{listener:?} listening, {dialler:?} dialling, the {holds} holding the token"
            );
        }
    }
}

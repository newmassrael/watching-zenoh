//
// Copyright (c) 2023 ZettaScale Technology
//
// This program and the accompanying materials are made available under the
// terms of the Eclipse Public License 2.0 which is available at
// http://www.eclipse.org/legal/epl-2.0, or the Apache License, Version 2.0
// which is available at https://www.apache.org/licenses/LICENSE-2.0.
//
// SPDX-License-Identifier: EPL-2.0 OR Apache-2.0
//
// Contributors:
//   ZettaScale Zenoh Team, <zenoh@zettascale.tech>
//
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
// Modified by newmassrael in 2026 for watching-zenoh. Derived from zenoh 1.10.2, file
// src/api/session.rs (https://github.com/eclipse-zenoh/zenoh, tag 1.10.2). This is a partial
// derivative and a modified one: what is here are this crate's own tests of a router's admin
// space; upstream has no file of them, and none of them is upstream's.

//! The admin space a router answers, byte for byte: every document under `@/<zid>/router/**` a
//! router holding one client answers its own query with, as (key, encoding, payload), against the
//! fixed bytes of `admin_bytes.expected`, with the values a feature of the build decides stated
//! (`expected`). The bytes are the reference, never another engine's
//! answer: each engine is judged against them alone, the cooperative engine's router here in the
//! simulated world (`crate::api::sim_world`), and the tokio engine's over the host's loopback
//! (`admin_bytes_host`), so either half goes with its engine and the reference stays.
//!
//! The router asks its own space, so no reply waits on a link. The locators are bytes no engine
//! chooses, the world's or the host stack's, as is the default count of sending threads, which the
//! host's processors choose; they and the crate's version are named before the comparison.

use super::*;

/// The router's id, as zenoh prints it.
pub(super) const ROUTER: &str = "a1b2c3d4e5f60718";
/// The client's id.
pub(super) const CLIENT: &str = "f1e2d3c4b5a69788";
/// The bytes a router answers, its locators and the crate's version named, and each value a
/// feature of the build decides left as a name of [`decided`] for `expected` to state.
const EXPECTED: &str = include_str!("admin_bytes.expected");
/// The queryables a router of every build holds here: its runtime's admin space and the client's.
const QUERYABLES: usize = 2;
/// The queryables the router's session adds of its own admin space where the build has it
/// (`api::admin::init`, under `unstable`): its space and the advanced publisher's beside it. Both
/// are the session's alone (`Locality::SessionLocal`), which the tokio engine's tables count and
/// the cooperative engine's router is not told.
const OWN_ADMIN_QUERYABLES: usize = if false { 2 } else { 0 };

/// The legs a build with `plugins` answers of the plugins started on the node, as its surface lists
/// them: each plugin's row, the path it was started from and what it says of itself.
const PLUGIN_LEGS: &str = concat!(
    r#"{"key":"@/a1b2c3d4e5f60718/router/plugins/*","#,
    r#""encoding":"application/json","cardinality":"per-item"},"#,
    r#"{"key":"@/a1b2c3d4e5f60718/router/status/plugins/*/__path__","#,
    r#""encoding":"text/plain","cardinality":"per-item"},"#,
    r#"{"key":"@/a1b2c3d4e5f60718/router/status/plugins/*/**","#,
    r#""encoding":"application/json","cardinality":"per-item"},"#,
);

/// Each name `EXPECTED` holds in place of a value a feature of the build decides, with the value of
/// this build: the shared memory of the client's session, which both ends negotiate where the build
/// carries `shared-memory`; the router's queryable rows; and what `plugins` decides, which is
/// whether the root lists the plugins started (none is) or is silent of them and says so, whether
/// the surface lists their legs, and whether a write of the configuration names a storage or a
/// volume.
fn decided() -> [(&'static str, String); 7] {
    let with_plugins =
        |on: &str, off: &str| String::from(if cfg!(feature = "plugins") { on } else { off });
    [
        ("<shm>", cfg!(feature = "shared-memory").to_string()),
        (
            "<queryable rows>",
            (QUERYABLES + OWN_ADMIN_QUERYABLES).to_string(),
        ),
        ("<plugins>", with_plugins("{}", "null")),
        ("<plugin legs>", with_plugins(PLUGIN_LEGS, "")),
        ("<unspoken>", with_plugins("", r#""plugins""#)),
        (
            "<plugins null>",
            with_plugins(
                "",
                r#"{"path":"plugins","null_is":"silence","reason":"feature_off"},"#,
            ),
        ),
        (
            "<storage actions>",
            with_plugins(
                r#""storage-add","storage-del","volume-add","volume-del","#,
                "",
            ),
        ),
    ]
}

/// The bytes this build's router answers: `EXPECTED` with each value of [`decided`] stated.
pub(super) fn expected() -> String {
    decided()
        .iter()
        .fold(String::from(EXPECTED), |text, (name, value)| {
            text.replace(name, value)
        })
}
/// The legs of the client's three declarations in the router's space.
pub(super) const DECLARED: [&str; 3] = [
    "subscriber/demo/admin/sub",
    "queryable/demo/admin/qbl",
    "token/demo/admin/token",
];

/// The router that listens on `locator` and answers its admin space.
pub(super) fn router_config(locator: &str) -> Config {
    Config::from_json5(&format!(
        r#"{{ id: "{ROUTER}", mode: "router",
              listen: {{ endpoints: ["{locator}"] }},
              scouting: {{ multicast: {{ enabled: false }} }},
              adminspace: {{ enabled: true }} }}"#
    ))
    .expect("a configuration zenoh reads")
}

/// The client that dials `locator`.
pub(super) fn client_config(locator: &str) -> Config {
    Config::from_json5(&format!(
        r#"{{ id: "{CLIENT}", mode: "client",
              connect: {{ endpoints: ["{locator}"] }},
              scouting: {{ multicast: {{ enabled: false }} }} }}"#
    ))
    .expect("a configuration zenoh reads")
}

/// What the client declares, which the router's space lists: a subscriber, a queryable and a
/// token, held for as long as the value is.
pub(super) type Declared = (
    crate::pubsub::Subscriber<()>,
    crate::query::Queryable<()>,
    crate::liveliness::LivelinessToken,
);

/// Declare the client's three entities.
pub(super) fn declare_three(client: &Session) -> Declared {
    let subscriber = client
        .declare_subscriber("demo/admin/sub")
        .callback(|_| {})
        .wait()
        .expect("the client subscribes");
    let queryable = client
        .declare_queryable("demo/admin/qbl")
        .callback(|_| {})
        .wait()
        .expect("the client declares a queryable");
    let token = client
        .liveliness()
        .declare_token("demo/admin/token")
        .wait()
        .expect("the client declares a token");
    (subscriber, queryable, token)
}

/// The space the router asks its own query of.
pub(super) fn space() -> String {
    format!("@/{ROUTER}/router/**")
}

/// One line of a reply's document: `key`, encoding and payload separated by a tab. A compressed
/// payload is written as the document it carries, read back with the one codec of its content
/// encoding, while its encoding still names the compression.
pub(super) fn line_of(reply: &crate::query::Reply) -> Option<String> {
    let sample = reply.result().ok()?;
    let encoding = sample.encoding().to_string();
    let payload = sample.payload().to_bytes();
    let document = wz_admin::content_encoding::decoded(&encoding, &payload)
        .expect("a reply whose encoding claims gzip carries a gzip stream");
    Some(format!(
        "{}\t{}\t{}",
        sample.key_expr(),
        encoding,
        String::from_utf8_lossy(&document),
    ))
}

/// `lines`, sorted, one each, with the router's locator `router_at` named `tcp/<router>`, every
/// other `tcp/` locator `tcp/<client>`, the default count of sending threads named, and the
/// crate's version named: the router listens on the one, the client's link comes from a locator
/// the world or the host's stack chose, and the count is the host's processors' (upstream's
/// `commons/zenoh-config/src/defaults.rs` @ `let num = 1 + ((num_cpus::get() - 1) / 4);`).
pub(super) fn named(mut lines: Vec<String>, router_at: &str) -> String {
    lines.sort();
    let threads = *zenoh_config::Config::default()
        .transport()
        .link()
        .tx()
        .threads();
    name_locators(&(lines.join("\n") + "\n"), router_at)
        .replace(env!("CARGO_PKG_VERSION"), "<version>")
        .replace(&format!("\"threads\":{threads},"), "\"threads\":<threads>,")
        .replace(
            &format!("\"threads\":{threads}}}"),
            "\"threads\":<threads>}",
        )
}

/// `text` with `router_at` named `tcp/<router>` and every other `tcp/` locator `tcp/<client>`.
fn name_locators(text: &str, router_at: &str) -> String {
    const SCHEME: &str = "tcp/";
    let router = router_at.strip_prefix(SCHEME).unwrap_or(router_at);
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(at) = rest.find(SCHEME) {
        let (before, after) = rest.split_at(at + SCHEME.len());
        out.push_str(before);
        let address = after
            .bytes()
            .take_while(|byte| byte.is_ascii_alphanumeric() || b".:[]".contains(byte))
            .count();
        out.push_str(if &after[..address] == router {
            "<router>"
        } else {
            "<client>"
        });
        rest = &after[address..];
    }
    out.push_str(rest);
    out
}

/// What makes `answered` other bytes than `expected`, or `None` for the same bytes: the one
/// judge both halves read.
pub(super) fn differs(answered: &str, expected: &str) -> Option<String> {
    (answered != expected)
        .then(|| format!("--- answered ---\n{answered}--- expected ---\n{expected}--- end ---"))
}

/// `expected` with one byte changed: the CONTROL each half shows its judge red on.
pub(super) fn one_byte_changed(expected: &str) -> String {
    let at = expected.len() / 2;
    let mut bytes = expected.as_bytes().to_vec();
    bytes[at] = if bytes[at] == b'x' { b'y' } else { b'x' };
    String::from_utf8_lossy(&bytes).into_owned()
}

/// `text` names its locators as the router's and the client's, and the client's declarations
/// are in it.
pub(super) fn holds_the_declarations(text: &str) -> bool {
    DECLARED.iter().all(|leg| text.contains(leg))
}

/// `text` with the counters of its transports taken out of the metrics, which only a build with
/// `stats` says and which the expected bytes, written for one without, do not.
#[cfg(all(
    feature = "engine-coop",
    feature = "app-transport",
    feature = "program-driver",
    feature = "time-base",
    feature = "stats"
))]
fn without_the_counters(text: &str) -> String {
    let (before, counted) = text
        .split_once("# HELP zenoh_transports_opened ")
        .expect("a build with `stats` says how many transports are open");
    let (counters, after) = counted
        .split_once("# EOF")
        .expect("the metrics end where OpenMetrics says they do");
    assert!(counters.contains("zenoh_tx_bytes_total{"), "{counters}");
    format!("{before}# EOF{after}")
}

/// A router of the cooperative engine holding one client that declared a subscriber, a queryable
/// and a token answers the expected bytes: its root with the client's session, its metrics, its
/// configuration, each entity with its sources, its graph, its tables' limits and its surface.
/// CONTROL: the same answer against the expected bytes with one byte changed is judged other bytes.
/// Turned red by an answer that adds or drops a document, or another byte of one.
#[cfg(all(
    feature = "engine-coop",
    feature = "app-transport",
    feature = "program-driver",
    feature = "time-base"
))]
#[test]
fn a_router_answers_its_admin_space_in_the_expected_bytes() {
    use crate::api::sim_world::World;

    let world = World::new();
    let router_at = World::locator(0);
    let router = world
        .open(router_config(&router_at))
        .expect("the router opens");
    let client = world
        .open(client_config(&router_at))
        .expect("the client opens");
    let _declared = declare_three(&client);
    world.turns_to_rest();
    let replies = router
        .get(space().as_str())
        .wait()
        .expect("the router asks");
    world.turns_to_rest();
    let mut lines = Vec::new();
    let mut replies_read = 0;
    let ended = loop {
        match replies.try_recv() {
            Ok(Some(reply)) => {
                replies_read += 1;
                lines.extend(line_of(&reply));
            }
            Ok(None) => break "the channel is empty",
            Err(_) => break "the channel is closed",
        }
    };
    let text = named(lines, &router_at);
    assert!(
        holds_the_declarations(&text),
        "the router did not hold the client's declarations once the world rested ({replies_read} \
         replies, then {ended}; {}):\n{text}",
        world.reading()
    );
    #[cfg(feature = "stats")]
    let text = without_the_counters(&text);
    let expected = expected();
    if let Some(difference) = differs(&text, &expected) {
        panic!("the router answered other bytes than the expected.\n{difference}");
    }
    assert!(
        differs(&text, &one_byte_changed(&expected)).is_some(),
        "CONTROL: one byte of the expected changed is judged other bytes"
    );
}

/// A client that asks a router its configuration is answered with none of the credentials the
/// router was given, over the link the answer crosses, whatever else the answer holds: that is what
/// the members missing of `admin_bytes.expected` mean, which states no credential to miss.
/// CONTROL: the configuration the router was opened with states the password in its own text, and
/// the answer states the user beside it. Turned red by a `config` leg that reports the
/// configuration as it was read.
#[cfg(all(
    feature = "engine-coop",
    feature = "app-transport",
    feature = "program-driver",
    feature = "time-base"
))]
#[test]
fn a_client_that_asks_a_routers_configuration_is_told_no_credential_of_it() {
    use crate::api::sim_world::World;

    const PASSWORD: &str = "0badc0de";
    let world = World::new();
    let router_at = World::locator(0);
    let mut config = router_config(&router_at);
    config
        .insert_json5(
            "transport/auth/usrpwd",
            &format!(r#"{{ user: "router-user", password: "{PASSWORD}" }}"#),
        )
        .expect("the configuration takes the credentials");
    assert!(
        config.to_string().contains(PASSWORD),
        "CONTROL: the configuration's own text states the password"
    );
    let _router = world.open(config).expect("the router opens");
    let client = world
        .open(client_config(&router_at))
        .expect("the client opens");
    world.turns_to_rest();
    let replies = client
        .get(format!("@/{ROUTER}/router/config"))
        .wait()
        .expect("the client asks");
    world.turns_to_rest();
    let mut lines = Vec::new();
    while let Ok(Some(reply)) = replies.try_recv() {
        lines.extend(line_of(&reply));
    }
    let [answer] = &lines[..] else {
        panic!("one document answers: {lines:?} ({})", world.reading());
    };
    assert!(
        answer.contains(r#""user":"router-user""#),
        "CONTROL: the answer is of the section that holds the password: {answer}"
    );
    assert!(!answer.contains(PASSWORD), "{answer}");
}

/// The reference holds each value a feature decides under its name, once, and what this build reads
/// of it leaves none unstated: it states the shared memory the build negotiates, and of the plugins
/// either the empty list and their legs or the silence, never both. Turned red by a name
/// `expected` does not fill, or one it fills against the build's features.
#[test]
fn the_reference_states_each_value_a_feature_of_the_build_decides() {
    let expected = expected();
    for (name, _) in decided() {
        assert_eq!(EXPECTED.matches(name).count(), 1, "the reference: {name}");
        assert!(!expected.contains(name), "{name} is stated");
    }
    for (said_by_plugins, text) in [
        (true, r#""plugins":{},"sessions""#),
        (true, r#"/router/status/plugins/*/**""#),
        (true, r#""unspoken":[],"#),
        (true, r#""storage-add""#),
        (false, r#""plugins":null,"sessions""#),
        (false, r#""unspoken":["plugins"],"#),
        (false, r#""reason":"feature_off""#),
    ] {
        assert_eq!(
            expected.contains(text),
            said_by_plugins == cfg!(feature = "plugins"),
            "{text}"
        );
    }
    let shm = format!("\"shm\":{}", cfg!(feature = "shared-memory"));
    assert!(expected.contains(&shm), "{shm}");
    let rows = format!(
        "/router/zext/limits/queryable\tapplication/json\t{{\"limit\":null,\"rows\":{},",
        QUERYABLES + OWN_ADMIN_QUERYABLES
    );
    assert!(expected.contains(&rows), "{rows}");
}

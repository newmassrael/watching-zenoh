// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! What a peer sees of the library's defaults, where they are zenoh-pico's and not zenoh's: a
//! session whose program states no policy.
//!
//! - A connection whose handshake fails is told why by a Close before it is closed, as zenoh-pico
//!   promises (`vendor/zenoh-pico/include/zenoh-pico/protocol/definitions/transport.h` @
//!   `//     1) in response to an OPEN message which is not accepted;`) and zenoh does, where
//!   zenoh-pico's accept task writes nothing (the policy `establishment-failure`).
//! - A group to listen on that names no interface is refused, as zenoh-pico's listen has no link
//!   for it (`vendor/zenoh-pico/src/link/multicast/udp.c` @ `if (iface == NULL) {`), where zenoh
//!   joins it (the policy `multicast-link-requires-iface`).
//! - A subscriber is announced on the key the program handed and a liveliness token and a
//!   liveliness subscriber declare their whole key first (the policy `entity-key-declaration`),
//!   where zenoh announces a subscriber on its own declaration and declares nothing for the two
//!   others: a build that states zenoh's value sends zenoh's.
//! - An idle link sends the keep-alives in a lease that zenoh-pico's lease task sends, where zenoh
//!   sends one more: the conformance suite's PICS answers the number.
//!
//! The sessions are sessions of the simulated world (`crate::world`) over streams of the program's
//! transport (`crate::streams`), so what a listener writes on a link is what its program is handed,
//! the same on every host. No socket is opened.
#![cfg(feature = "link-tcp")]
#![cfg(all(
    feature = "peer",
    feature = "app-transport",
    feature = "time-base",
    feature = "session-step",
    feature = "config-drive",
    feature = "multi-thread"
))]

use wz_capi_pico::{
    z_config_default, z_config_loan_mut, z_owned_config_t, zp_config_insert, Z_CONFIG_MODE_KEY,
    Z_OK,
};

use wz_conformance_suite::upper::number_answered;

use crate::streams::{Handed, Streams};
use crate::wire::keep_alives;
use crate::world::{World, TURN_MS};

/// A peer's config that states nothing else.
fn peer() -> z_owned_config_t {
    // SAFETY: the config is made here; the value is a C string.
    unsafe {
        let mut cfg: z_owned_config_t = std::mem::zeroed();
        assert_eq!(z_config_default(&mut cfg), Z_OK);
        assert_eq!(
            zp_config_insert(
                z_config_loan_mut(&mut cfg),
                Z_CONFIG_MODE_KEY,
                c"peer".as_ptr()
            ),
            Z_OK
        );
        cfg
    }
}

/// A bare peer sends an OpenSyn where the listener awaits an InitSyn: the listener's program is
/// handed a Close with the reason INVALID for it, then the link's close, and nothing else. Turned
/// red by a listener that lets go of the link with nothing written on it.
#[test]
fn a_connection_whose_handshake_fails_is_told_why_before_it_is_closed() {
    let _program = crate::programs::admit();
    /// An OpenSyn of a cookie one byte long, behind the two bytes a stream gives its length.
    const OPEN_SYN: [u8; 7] = [5, 0, 0x02, 0x0a, 0x00, 0x01, 0x5a];
    /// A Close of the link with the reason INVALID, behind its length.
    const CLOSE_INVALID: [u8; 4] = [2, 0, 0x03, 0x02];
    let world = World::new();
    let streams = Streams::new();
    streams.record_next();
    // SAFETY: a fresh config, which the open consumes.
    let listener = unsafe { streams.open_listening(&world, &mut peer()) };

    let refused = streams.dial_bare(&OPEN_SYN);
    let handed = || -> Vec<Handed> {
        let all = streams.handed().into_iter();
        all.filter_map(|(link, what)| (link == refused).then_some(what))
            .collect()
    };
    world.until("the listener lets the refused link go", || {
        handed().contains(&Handed::Closed)
    });
    assert_eq!(
        handed(),
        [Handed::Bytes(CLOSE_INVALID.to_vec()), Handed::Closed],
        "what the refused peer was told"
    );

    world.close(listener);
}

/// Each end of an idle link of sessions nobody configures sends a keep-alive each time the lease the
/// PICS answers divided by the keep-alives it answers has passed. Turned red by a session that
/// divides its lease by another number, or keeps another lease.
#[test]
fn an_idle_link_sends_the_keep_alives_in_a_lease_that_the_pics_answers() {
    let _program = crate::programs::admit();
    let answered = |item| number_answered("wz-pico", item).expect("a number");
    let every_ms = answered("T-LEASE") / answered("T-KA-PER-LEASE");
    let world = World::new();
    let streams = Streams::new();
    let ends = [Streams::open_listening, Streams::open_dialling].map(|open| {
        let session = streams.next_session();
        streams.record_next();
        // SAFETY: a fresh config, which the open consumes.
        (session, unsafe { open(&streams, &world, &mut peer()) })
    });
    // The interval a session opens in is one it spoke in, and sends none.
    world.for_ms(answered("T-LEASE"));
    for (session, _) in &ends {
        let keep_alive_at = || {
            let sent = || keep_alives(&streams.sent_by(*session).concat());
            let before = sent();
            world.until("the idle link's keep-alive", || sent() > before);
            world.now_ms()
        };
        let mut last = keep_alive_at();
        for _ in 0..2 {
            let next = keep_alive_at();
            // A tick is judged at the first turn past its end, and the next begins where it ended.
            assert!(
                (next - last).abs_diff(every_ms) <= TURN_MS,
                "session {session} sent one after {} ms, not {every_ms}",
                next - last
            );
            last = next;
        }
    }
    for (_, node) in ends {
        world.close(node);
    }
}

/// A session told to listen on a group whose locator names no interface is refused with the code
/// zenoh-pico's listen answers a locator it has no link for. The CONTROL is the same group with an
/// interface named, which is past that judgement: its open asks the program for the link, and the
/// program refuses every group. Turned red by a library whose sessions open at zenoh's value, which asks
/// for a link of the first group too.
#[cfg(feature = "multicast-transport")]
#[test]
fn a_group_to_listen_on_that_names_no_interface_is_no_link() {
    use wz_capi_pico::result::Z_ERR_CONFIG_LOCATOR_SCHEMA_UNKNOWN;
    use wz_capi_pico::Z_CONFIG_LISTEN_KEY;

    let _program = crate::programs::admit();
    let world = World::new();
    let streams = Streams::new();
    streams.refuse_groups();
    let refused = |group| {
        // SAFETY: a fresh config, which the open consumes.
        unsafe { streams.open_with(&world, &mut peer(), &[(Z_CONFIG_LISTEN_KEY, group)]) }
            .err()
            .expect("the program refuses every group")
    };
    assert_eq!(
        refused(c"udp/224.0.0.224:7447"),
        Z_ERR_CONFIG_LOCATOR_SCHEMA_UNKNOWN
    );
    assert_ne!(
        refused(c"udp/224.0.0.224:7447#iface=lan7"),
        Z_ERR_CONFIG_LOCATOR_SCHEMA_UNKNOWN,
        "CONTROL: a group on an interface is one the session has a link for"
    );
}

/// Readers of the bytes the recorded links were handed, as zenoh 1.x writes them; only the
/// liveliness tests read them.
#[cfg(feature = "liveliness")]
mod wire {
    use crate::streams::{Handed, Streams};

    /// Skip the zenoh int at the start of `bytes`: its value and what follows it.
    pub(super) fn zint(bytes: &[u8]) -> (u64, &[u8]) {
        let mut value = 0u64;
        for (at, byte) in bytes.iter().enumerate() {
            value |= u64::from(byte & 0x7f) << (7 * at);
            if byte & 0x80 == 0 {
                return (value, &bytes[at + 1..]);
            }
        }
        (value, &[])
    }

    /// Skip the chain of extensions at the start of `bytes`: what follows its last.
    pub(super) fn after_extensions(mut bytes: &[u8]) -> &[u8] {
        while let [header, rest @ ..] = bytes {
            bytes = match (header >> 5) & 0x3 {
                1 => zint(rest).1,
                2 => {
                    let (len, body) = zint(rest);
                    let len = usize::try_from(len).unwrap_or(usize::MAX);
                    &body[len.min(body.len())..]
                }
                _ => rest,
            };
            if header & 0x80 == 0 {
                break;
            }
        }
        bytes
    }

    /// A key expression on the wire: its scope, the text after it where `named`, and what follows.
    fn wire_expr(bytes: &[u8], named: bool) -> (u64, String, &[u8]) {
        let (scope, rest) = zint(bytes);
        if !named {
            return (scope, String::new(), rest);
        }
        let (len, rest) = zint(rest);
        let len = usize::try_from(len).unwrap_or(usize::MAX).min(rest.len());
        let (text, rest) = rest.split_at(len);
        (scope, String::from_utf8_lossy(text).into_owned(), rest)
    }

    /// What the dialler told its peer of each key expression, subscriber, token and liveliness
    /// Interest whose key begins with `demo/ek`, in order, each key as it named it: a key
    /// expression declaration as `keyexpr <key>`, a subscriber and a token as `<kind> <key>`
    /// where the key goes whole and `<kind> [<declared key>]<rest>` where it goes by a
    /// declaration, and an Interest as `interest <header> <options> <key>`, its two bytes in hex.
    /// The bytes are the batches of the recorded transport, each behind its length in two bytes,
    /// little-endian; a batch of no frame tells no key. Read by hand, as zenoh 1.x writes the
    /// messages (`commons/zenoh-codec/src/network/interest.rs` @
    /// `self.write(&mut *writer, x.options())?;`), so that the bytes are the wire's and not a
    /// decoder's reading of them.
    pub(super) fn keys_told(streams: &Streams) -> Vec<String> {
        let mut bytes = Vec::new();
        for (_, handed) in streams.handed() {
            if let Handed::Bytes(sent) = handed {
                bytes.extend_from_slice(&sent);
            }
        }
        let mut declared = std::collections::HashMap::new();
        let mut told = Vec::new();
        let mut rest = &bytes[..];
        while let [low, high, tail @ ..] = rest {
            let length = usize::from(u16::from_le_bytes([*low, *high]));
            let (batch, after) = tail.split_at(length.min(tail.len()));
            rest = after;
            let Some((&header, body)) = batch.split_first() else {
                continue;
            };
            if header & 0x1f != wz_codecs::wire_const::T_MID_FRAME {
                continue;
            }
            let mut message = zint(body).1;
            if header & 0x80 != 0 {
                message = after_extensions(message);
            }
            while let [header, body @ ..] = message {
                let (named, next) = match header & 0x1f {
                    // Declare: an Interest's id where I, its extensions, then the declaration.
                    0x1e => {
                        let mut body = body;
                        if header & 0x20 != 0 {
                            body = zint(body).1;
                        }
                        if header & 0x80 != 0 {
                            body = after_extensions(body);
                        }
                        let Some((&inner, body)) = body.split_first() else {
                            break;
                        };
                        let (id, body) = zint(body);
                        let kind = match inner & 0x1f {
                            0x00 => "keyexpr",
                            0x02 => "subscriber",
                            0x06 => "token",
                            // A Final or a retraction: no key the tests read, and no more of the
                            // frame is read past it.
                            _ => break,
                        };
                        let (scope, suffix, body) = wire_expr(body, inner & 0x20 != 0);
                        let body = if inner & 0x80 != 0 {
                            after_extensions(body)
                        } else {
                            body
                        };
                        let key = match declared.get(&scope) {
                            Some(prefix) if scope != 0 => format!("[{prefix}]{suffix}"),
                            _ => suffix.clone(),
                        };
                        if kind == "keyexpr" {
                            declared.insert(id, suffix.clone());
                            (format!("keyexpr {suffix}"), body)
                        } else {
                            (format!("{kind} {key}"), body)
                        }
                    }
                    // Interest: its id, then its options and the key it restricts to, unless Final.
                    0x19 => {
                        let body = zint(body).1;
                        if header & 0x60 == 0 {
                            break;
                        }
                        let Some((&options, body)) = body.split_first() else {
                            break;
                        };
                        let (key, body) = if options & 0x10 != 0 {
                            let (scope, suffix, body) = wire_expr(body, options & 0x20 != 0);
                            let key = match declared.get(&scope) {
                                Some(prefix) if scope != 0 => format!("[{prefix}]{suffix}"),
                                _ => suffix,
                            };
                            (key, body)
                        } else {
                            (String::new(), body)
                        };
                        let body = if header & 0x80 != 0 {
                            after_extensions(body)
                        } else {
                            body
                        };
                        (format!("interest {header:#04x} {options:#04x} {key}"), body)
                    }
                    _ => break,
                };
                if named.contains("demo/ek") {
                    told.push(named);
                }
                message = next;
            }
        }
        told
    }
}

/// A dialling peer declares a subscriber on a key with no wild chunk, one on a key with one, one on
/// a key that opens wild, a liveliness token and a liveliness subscriber, each on a key the program
/// handed undeclared: what it tells the listener of them is the library's
/// `entity-key-declaration`. zenoh-pico's, the default, declares each subscriber's non-wild prefix
/// and announces the subscriber on the caller's key whole (`vendor/zenoh-pico/src/net/primitives.c`
/// @ `_z_declared_keyexpr_declare_non_wild_prefix(zn, &s._key, keyexpr)`), and declares the whole
/// key of the token and of the liveliness subscriber and names them by it
/// (`vendor/zenoh-pico/src/net/liveliness.c` @
/// `_Z_RETURN_IF_ERR(_z_declared_keyexpr_declare(zn, &ke, keyexpr));`). zenoh's announces a
/// subscriber on its own declaration, by the id alone where the key has no wild chunk and by the
/// id and the rest of the key otherwise (`zenoh/src/api/builders/subscriber.rs` @
/// `key_expr = self.session.declare_nonwild_prefix(key_expr)?;`), and names the token and the
/// Interest by the key whole, declaring nothing (`zenoh/src/api/session.rs` @
/// `wire_expr: key_expr.to_wire(self).to_owned(),`). Under both the Interest asks for the
/// tokens and the key expressions on its key in the sender's mapping (options K 0x01, T 0x08,
/// R 0x10, M 0x40, and N 0x20 where the key has a rest:
/// `commons/zenoh-protocol/src/network/interest.rs` @
/// `const NAMED: InterestOptions = InterestOptions::options(1 << 5);`), in the future mode (header
/// 0x59), with the QoS extension only where the build's `liveliness-interest-qos` is `carry`
/// (header 0xd9, as upstream's `ext_qos: interest::ext::QoSType::INTEREST,`). A key that
/// opens wild has no prefix to declare and goes whole under both. A build whose
/// `liveliness-interest-keyexprs` is `omit` leaves K out of the Interest and nothing else, the
/// key named as the build's `entity-key-declaration` names it. Turned red by
/// a door that reads its kind's rule from anything but its session's value
/// (`EntityFacts::key_rule` in `src/door.rs`).
#[cfg(feature = "liveliness")]
#[test]
fn each_entity_names_its_key_as_the_builds_entity_key_declaration_says() {
    use wz_session_core::policy::{EntityKeyDeclaration, Original};

    let _program = crate::programs::admit();
    let told = entities_told(peer());
    assert_eq!(
        told,
        entities_want(EntityKeyDeclaration::of_original(Original::ZenohPico)),
        "what the dialler told of its entities' keys"
    );
}

/// Two dialling peers of one build, each stating its own `entity-key-declaration`, tell the
/// listener their entities' keys each as its own value says: the value is the session's, chosen as
/// it opens, and not the build's. Turned red by a policy the API layer refuses as one only the build
/// decides, or a door that reads its kind's rule from the build and not from its session
/// (`EntityFacts::key_rule` in `src/door.rs`).
#[cfg(all(feature = "liveliness", feature = "config-policy"))]
#[test]
fn each_session_of_one_build_names_its_entities_keys_as_its_own_value_says() {
    use wz_session_core::policy::EntityKeyDeclaration;

    let _program = crate::programs::admit();
    for (value, keys) in [
        (c"zenoh", EntityKeyDeclaration::Zenoh),
        (c"zenoh-pico", EntityKeyDeclaration::ZenohPico),
    ] {
        let told = entities_told(stating(peer(), c"entity-key-declaration", value));
        assert_eq!(
            told,
            entities_want(keys),
            "what a dialler at {value:?} told of its entities' keys"
        );
    }
}

/// Two dialling peers of one build, each stating its own `retraction-naming`, retract a liveliness
/// token each as its own value says: by its id alone under upstream's `none`, naming its key beside
/// the id (the retraction's extension) under zenoh-pico's `declared`. Turned red by a policy the
/// API layer refuses as one only the build decides, or a retraction that reads the build's value.
#[cfg(all(feature = "liveliness", feature = "config-policy"))]
#[test]
fn each_session_of_one_build_retracts_a_token_as_its_own_retraction_naming_says() {
    let _program = crate::programs::admit();
    for (value, names_key) in [(c"none", false), (c"declared", true)] {
        let named = token_retractions(stating(peer(), c"retraction-naming", value));
        assert_eq!(
            named,
            vec![names_key],
            "whether a dialler at {value:?} named the token's key in its retraction"
        );
    }
}

/// `cfg` with `policy` stated at `value` through the API layer, which admits it.
#[cfg(all(feature = "liveliness", feature = "config-policy"))]
fn stating(
    mut cfg: z_owned_config_t,
    policy: &std::ffi::CStr,
    value: &std::ffi::CStr,
) -> z_owned_config_t {
    // SAFETY: the config is live and owned here; the two strings are C strings.
    let rc = unsafe {
        wz_capi_pico::config_policy::zext_config_set_policy(
            z_config_loan_mut(&mut cfg),
            policy.as_ptr(),
            value.as_ptr(),
        )
    };
    assert_eq!(rc, Z_OK, "{policy:?} = {value:?}");
    cfg
}

/// What a peer of `dialler`'s config tells a listener of its entities' keys: it declares a
/// subscriber on a key with no wild chunk, one on a key with one, one on a key that opens wild, a
/// liveliness token and a liveliness subscriber, each on a key the program handed undeclared.
#[cfg(feature = "liveliness")]
fn entities_told(mut dialler: z_owned_config_t) -> Vec<String> {
    use wz_capi_pico::liveliness::{
        z_liveliness_declare_subscriber, z_liveliness_declare_token, z_liveliness_token_move,
        z_liveliness_undeclare_token, z_owned_liveliness_token_t,
    };
    use wz_capi_pico::{
        z_closure_sample, z_closure_sample_move, z_declare_subscriber, z_owned_closure_sample_t,
        z_owned_subscriber_t, z_session_loan, z_view_keyexpr_from_str, z_view_keyexpr_loan,
        z_view_keyexpr_t,
    };

    unsafe extern "C" fn no_sample(
        _sample: *const wz_capi_pico::z_loaned_sample_t,
        _ctx: *mut core::ffi::c_void,
    ) {
    }

    let world = World::new();
    let streams = Streams::new();
    // SAFETY: fresh configs, which the opens consume.
    let listener = unsafe { streams.open_listening(&world, &mut peer()) };
    streams.record_next();
    // SAFETY: as above.
    let dialler = unsafe { streams.open_dialling(&world, &mut dialler) };
    world.until("the dialler to hold its face", || {
        world.faces_up(&dialler) > 0
    });

    let mut subscribers: Vec<z_owned_subscriber_t> = Vec::new();
    let mut tokens: Vec<z_owned_liveliness_token_t> = Vec::new();
    for (kind, key) in [
        ("subscriber", c"demo/ek/sub"),
        ("subscriber", c"demo/ek/*/w"),
        ("subscriber", c"**/demo/ek/x"),
        ("token", c"demo/ek/token"),
        ("liveliness", c"demo/ek/alive/**"),
    ] {
        // SAFETY: the view, the closure and the handles are live values of this frame, each
        // handle let go of by the session's close.
        unsafe {
            let mut view: z_view_keyexpr_t = std::mem::zeroed();
            assert_eq!(z_view_keyexpr_from_str(&mut view, key.as_ptr()), Z_OK);
            let mut closure: z_owned_closure_sample_t = std::mem::zeroed();
            z_closure_sample(&mut closure, Some(no_sample), None, std::ptr::null_mut());
            let rc = match kind {
                "token" => {
                    tokens.push(std::mem::zeroed());
                    z_liveliness_declare_token(
                        z_session_loan(&*dialler),
                        tokens.last_mut().unwrap(),
                        z_view_keyexpr_loan(&view),
                        std::ptr::null(),
                    )
                }
                "liveliness" => {
                    subscribers.push(std::mem::zeroed());
                    z_liveliness_declare_subscriber(
                        z_session_loan(&*dialler),
                        subscribers.last_mut().unwrap(),
                        z_view_keyexpr_loan(&view),
                        z_closure_sample_move(&mut closure),
                        std::ptr::null_mut(),
                    )
                }
                _ => {
                    subscribers.push(std::mem::zeroed());
                    z_declare_subscriber(
                        z_session_loan(&*dialler),
                        subscribers.last_mut().unwrap(),
                        z_view_keyexpr_loan(&view),
                        z_closure_sample_move(&mut closure),
                        std::ptr::null(),
                    )
                }
            };
            assert_eq!(rc, Z_OK, "{kind} on {key:?}");
        }
    }
    world.until("the listener to be told the liveliness subscriber", || {
        wire::keys_told(&streams)
            .iter()
            .any(|told| told.starts_with("interest"))
    });
    let told = wire::keys_told(&streams);

    // SAFETY: each handle was declared above and is let go of once, here.
    unsafe {
        for subscriber in &mut subscribers {
            wz_capi_pico::z_subscriber_drop(wz_capi_pico::z_subscriber_move(subscriber));
        }
        for token in &mut tokens {
            assert_eq!(
                z_liveliness_undeclare_token(z_liveliness_token_move(token)),
                Z_OK
            );
        }
    }
    world.close(dialler);
    world.close(listener);
    told
}

/// What [`entities_told`] reads from a dialler whose `entity-key-declaration` is `keys`.
#[cfg(feature = "liveliness")]
fn entities_want(keys: wz_session_core::policy::EntityKeyDeclaration) -> Vec<String> {
    use wz_session_core::policy::{
        EntityKeyDeclaration, LivelinessInterestKeyexprs, LivelinessInterestQos, Original,
        SessionPolicy,
    };

    let asked = match SessionPolicy::of_original(Original::ZenohPico).liveliness_interest_keyexprs()
    {
        LivelinessInterestKeyexprs::Ask => 0x01,
        LivelinessInterestKeyexprs::Omit => 0x00,
    };
    let header = match SessionPolicy::of_original(Original::ZenohPico).liveliness_interest_qos() {
        LivelinessInterestQos::Omit => 0x59u8,
        LivelinessInterestQos::Carry => 0xd9,
    };
    let interest =
        |options: u8, key: &str| format!("interest {header:#04x} {:#04x} {key}", options | asked);
    match keys {
        EntityKeyDeclaration::ZenohPico => [
            "keyexpr demo/ek/sub",
            "subscriber demo/ek/sub",
            "keyexpr demo/ek",
            "subscriber demo/ek/*/w",
            "subscriber **/demo/ek/x",
            "keyexpr demo/ek/token",
            "token [demo/ek/token]",
            "keyexpr demo/ek/alive/**",
            interest(0x58, "[demo/ek/alive/**]").as_str(),
        ]
        .map(str::to_owned)
        .to_vec(),
        EntityKeyDeclaration::Zenoh => [
            "keyexpr demo/ek/sub",
            "subscriber [demo/ek/sub]",
            "keyexpr demo/ek",
            "subscriber [demo/ek]/*/w",
            "subscriber **/demo/ek/x",
            "token demo/ek/token",
            interest(0x78, "demo/ek/alive/**").as_str(),
        ]
        .map(str::to_owned)
        .to_vec(),
    }
}

/// Whether each liveliness token a peer of `dialler`'s config retracts names its key beside its id:
/// it declares one token on a key the program handed undeclared and retracts it, and what the
/// listener is handed of the retraction is read, the key of the `UndeclareToken`'s wire
/// expression extension, which names none where it is absent or empty
/// (`commons/zenoh-codec/src/network/declare.rs` @ `let token::UndeclareToken { id, ext_wire_expr } = x;`).
#[cfg(all(feature = "liveliness", feature = "config-policy"))]
fn token_retractions(mut dialler: z_owned_config_t) -> Vec<bool> {
    use wz_capi_pico::liveliness::{
        z_liveliness_declare_token, z_liveliness_token_move, z_liveliness_undeclare_token,
        z_owned_liveliness_token_t,
    };
    use wz_capi_pico::{
        z_session_loan, z_view_keyexpr_from_str, z_view_keyexpr_loan, z_view_keyexpr_t,
    };

    let world = World::new();
    let streams = Streams::new();
    // SAFETY: fresh configs, which the opens consume.
    let listener = unsafe { streams.open_listening(&world, &mut peer()) };
    streams.record_next();
    // SAFETY: as above.
    let dialler = unsafe { streams.open_dialling(&world, &mut dialler) };
    world.until("the dialler to hold its face", || {
        world.faces_up(&dialler) > 0
    });
    // SAFETY: the view and the token are live values of this frame, the token let go of once.
    unsafe {
        let mut view: z_view_keyexpr_t = std::mem::zeroed();
        assert_eq!(
            z_view_keyexpr_from_str(&mut view, c"demo/rn/token".as_ptr()),
            Z_OK
        );
        let mut token: z_owned_liveliness_token_t = std::mem::zeroed();
        assert_eq!(
            z_liveliness_declare_token(
                z_session_loan(&*dialler),
                &mut token,
                z_view_keyexpr_loan(&view),
                std::ptr::null(),
            ),
            Z_OK
        );
        assert_eq!(
            z_liveliness_undeclare_token(z_liveliness_token_move(&mut token)),
            Z_OK
        );
    }
    world.until("the listener to be handed the token's retraction", || {
        !retractions_told(&streams).is_empty()
    });
    let told = retractions_told(&streams);
    world.close(dialler);
    world.close(listener);
    told
}

/// Whether each `UndeclareToken` the recorded links were handed names a key, in order: its wire
/// expression extension (flags, scope, suffix) with a scope or a suffix.
#[cfg(all(feature = "liveliness", feature = "config-policy"))]
fn retractions_told(streams: &Streams) -> Vec<bool> {
    let mut bytes = Vec::new();
    for (_, handed) in streams.handed() {
        if let Handed::Bytes(sent) = handed {
            bytes.extend_from_slice(&sent);
        }
    }
    let mut told = Vec::new();
    let mut rest = &bytes[..];
    while let [low, high, tail @ ..] = rest {
        let length = usize::from(u16::from_le_bytes([*low, *high]));
        let (batch, after) = tail.split_at(length.min(tail.len()));
        rest = after;
        let Some((&header, body)) = batch.split_first() else {
            continue;
        };
        if header & 0x1f != wz_codecs::wire_const::T_MID_FRAME {
            continue;
        }
        let mut message = wire::zint(body).1;
        if header & 0x80 != 0 {
            message = wire::after_extensions(message);
        }
        // Each Declare of the frame up to the first message of another kind, whose length this
        // reader does not take.
        while let [header, body @ ..] = message {
            if header & 0x1f != 0x1e {
                break;
            }
            let mut body = body;
            if header & 0x20 != 0 {
                body = wire::zint(body).1;
            }
            if header & 0x80 != 0 {
                body = wire::after_extensions(body);
            }
            let Some((&inner, body)) = body.split_first() else {
                break;
            };
            if inner & 0x1f != 0x07 {
                break;
            }
            let body = wire::zint(body).1;
            let Some((&ext, body)) = body.split_first().filter(|_| inner & 0x80 != 0) else {
                told.push(false);
                message = body;
                continue;
            };
            let (length, body) = wire::zint(body);
            let length = usize::try_from(length)
                .unwrap_or(usize::MAX)
                .min(body.len());
            let (value, body) = body.split_at(length);
            let named = match value.split_first() {
                Some((_flags, scoped)) => {
                    let (scope, suffix) = wire::zint(scoped);
                    scope != 0 || !suffix.is_empty()
                }
                None => false,
            };
            told.push(named);
            message = if ext & 0x80 != 0 {
                wire::after_extensions(body)
            } else {
                body
            };
        }
    }
    told
}

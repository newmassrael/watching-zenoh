// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
//
//! A session opened with its declarations and closed with them (`zext_open`, `zext_close`),
//! through the C doors as a program reaches them: the handles the open writes, the closures the
//! close drops once, a close that stops at a failed step, a close that refuses what is owed, and
//! links refused once the declarations are in.
//!
//! Each session is of the simulated world (`crate::world`) and listens over streams of the
//! program's transport (`crate::streams`): the doors are the subject, and no socket of the host
//! is opened. A locator another session of the streams listens on is refused as a host refuses a
//! second bind of a port.

#![cfg(all(
    feature = "open-declared",
    feature = "peer",
    feature = "app-transport",
    feature = "time-base",
    feature = "session-step",
    feature = "config-drive",
    feature = "multi-thread"
))]

use std::ffi::{c_void, CStr};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;

use wz_capi_pico::open_declared::{
    zext_close, zext_close_options_default, zext_close_options_t, zext_close_report_t,
    zext_declaration_data_t, zext_declaration_kind_t, zext_declaration_publisher_t,
    zext_declaration_subscriber_t, zext_declaration_t, zext_open, zext_open_options_default,
    zext_open_options_t, zext_session_start, ZEXT_CLOSE_KEEP_OPEN, ZEXT_CLOSE_PENDING_REFUSE,
    ZEXT_CLOSE_REPORT_NONE, ZEXT_CLOSE_REPORT_OVER, ZEXT_DECLARE_PUBLISHER,
    ZEXT_DECLARE_SUBSCRIBER, ZEXT_OPEN_START_LATER,
};
use wz_capi_pico::result::{
    ZEXT_ERR_SESSION_NOT_STARTED, ZEXT_ERR_UNSUPPORTED, Z_EINVAL, Z_ERR_NULL, Z_ERR_SESSION_CLOSED,
};
use wz_capi_pico::{
    z_bytes_copy_from_str, z_bytes_move, z_closure_sample, z_closure_sample_move, z_config_default,
    z_declare_publisher, z_delete, z_internal_bytes_check, z_internal_publisher_check,
    z_internal_subscriber_check, z_loaned_keyexpr_t, z_owned_bytes_t, z_owned_closure_sample_t,
    z_owned_config_t, z_owned_publisher_t, z_owned_subscriber_t, z_publisher_delete,
    z_publisher_loan, z_publisher_move, z_publisher_put, z_publisher_put_options_default,
    z_publisher_put_options_t, z_put, z_put_options_default, z_put_options_t, z_session_is_closed,
    z_session_loan, z_undeclare_publisher, z_view_keyexpr_from_str, z_view_keyexpr_loan,
    z_view_keyexpr_t, Z_OK,
};

use crate::streams::{Handed, Streams};
use crate::world::{Node, World};

unsafe extern "C" fn count_drop(context: *mut c_void) {
    // SAFETY: the counter the closure was made over, which outlives it.
    unsafe { &*context.cast_const().cast::<AtomicUsize>() }.fetch_add(1, Ordering::SeqCst);
}

/// A sample closure that calls nothing and counts its drops in `drops`.
fn counted_closure(drops: &AtomicUsize) -> z_owned_closure_sample_t {
    // SAFETY: `closure` is a live value of this frame; the context outlives every drop the
    // caller lets happen.
    unsafe {
        let mut closure: z_owned_closure_sample_t = std::mem::zeroed();
        assert_eq!(
            z_closure_sample(
                &mut closure,
                None,
                Some(count_drop),
                std::ptr::from_ref(drops).cast_mut().cast(),
            ),
            Z_OK
        );
        closure
    }
}

/// The view of `key`, which its loan borrows.
fn view(key: &CStr) -> z_view_keyexpr_t {
    // SAFETY: `view` is a live value of this frame and `key` a C string that outlives it.
    unsafe {
        let mut view: z_view_keyexpr_t = std::mem::zeroed();
        assert_eq!(z_view_keyexpr_from_str(&mut view, key.as_ptr()), Z_OK);
        view
    }
}

/// A subscriber element on `key`, stating `kind`.
fn subscriber(
    kind: zext_declaration_kind_t,
    key: *const z_loaned_keyexpr_t,
    callback: &mut z_owned_closure_sample_t,
    entity: *mut z_owned_subscriber_t,
) -> zext_declaration_t {
    // SAFETY: a move of a live closure, which the element hands on.
    let callback = unsafe { z_closure_sample_move(callback) };
    // SAFETY: a struct of plain fields, all-zero a valid start for the members set below.
    let mut element: zext_declaration_t = unsafe { std::mem::zeroed() };
    element.struct_size = std::mem::size_of::<zext_declaration_t>();
    element.kind = kind;
    element.keyexpr = key;
    element.data = zext_declaration_data_t {
        subscriber: zext_declaration_subscriber_t {
            callback,
            options: std::ptr::null(),
            entity,
        },
    };
    element
}

/// A publisher element on `key`.
fn publisher(
    key: *const z_loaned_keyexpr_t,
    entity: *mut z_owned_publisher_t,
) -> zext_declaration_t {
    // SAFETY: as in `subscriber`.
    let mut element: zext_declaration_t = unsafe { std::mem::zeroed() };
    element.struct_size = std::mem::size_of::<zext_declaration_t>();
    element.kind = ZEXT_DECLARE_PUBLISHER;
    element.keyexpr = key;
    element.data = zext_declaration_data_t {
        publisher: zext_declaration_publisher_t {
            options: std::ptr::null(),
            entity,
        },
    };
    element
}

/// A config of `streams` that listens on `locator`.
fn listening(streams: &Arc<Streams>, locator: &CStr) -> z_owned_config_t {
    // SAFETY: `config` is a live value of this frame.
    unsafe {
        let mut config: z_owned_config_t = std::mem::zeroed();
        assert_eq!(z_config_default(&mut config), Z_OK);
        streams.carry(&mut config);
        assert_eq!(
            wz_capi_pico::zp_config_insert(
                wz_capi_pico::z_config_loan_mut(&mut config),
                wz_capi_pico::Z_CONFIG_LISTEN_KEY,
                locator.as_ptr()
            ),
            Z_OK
        );
        config
    }
}

/// A session of `world` opened from `config` through `zext_open` with the `count` elements at
/// `declarations`: what the open answered when it refused.
///
/// # Safety
/// `declarations` holds `count` live elements, or is null with a count of 0.
unsafe fn open_with(
    world: &World,
    config: &mut z_owned_config_t,
    declarations: *mut zext_declaration_t,
    count: usize,
) -> Result<Node, i8> {
    // SAFETY: a struct of plain fields, which the door's default then fills to its size.
    let mut ext: zext_open_options_t = unsafe { std::mem::zeroed() };
    ext.struct_size = std::mem::size_of::<zext_open_options_t>();
    // SAFETY: `ext` is a live value of this frame, its size stated as a program states it.
    unsafe { zext_open_options_default(&mut ext) };
    ext.declarations = declarations;
    ext.count = count;
    // SAFETY: as the caller promises; `ext` outlives the call.
    unsafe {
        world.open_through(config, |session, moved| {
            zext_open(session, moved, std::ptr::null(), &ext)
        })
    }
}

/// A session of `world` left prepared by its open (`ZEXT_OPEN_START_LATER`), listening over
/// `streams`.
fn prepared(world: &World, streams: &Arc<Streams>) -> Node {
    prepared_from(world, &mut listening(streams, Streams::LOCATOR))
}

/// A session of `world` left prepared by its open (`ZEXT_OPEN_START_LATER`) from `config`.
fn prepared_from(world: &World, config: &mut z_owned_config_t) -> Node {
    // SAFETY: `ext` is a live value of this frame, its size stated as a program states it, and
    // names no declaration.
    unsafe {
        let mut ext: zext_open_options_t = std::mem::zeroed();
        ext.struct_size = std::mem::size_of::<zext_open_options_t>();
        zext_open_options_default(&mut ext);
        ext.start = ZEXT_OPEN_START_LATER;
        world
            .open_through(config, |session, moved| {
                zext_open(session, moved, std::ptr::null(), &ext)
            })
            .expect("a prepared session opens")
    }
}

/// What each write of a program answers on `node`: a put, a delete, and the same two through
/// `publisher`. Whatever each answers, the payload and the attachment it was moved are consumed.
fn writes(node: &Node, key: &CStr, publisher: &z_owned_publisher_t) -> [i8; 4] {
    let made = || {
        // SAFETY: a live value of this frame.
        unsafe {
            let mut payload: z_owned_bytes_t = std::mem::zeroed();
            assert_eq!(z_bytes_copy_from_str(&mut payload, c"w".as_ptr()), Z_OK);
            payload
        }
    };
    let key = view(key);
    let mut moved: [z_owned_bytes_t; 4] = std::array::from_fn(|_| made());
    let [payload, attachment, published, published_attachment] = &mut moved;
    // SAFETY: a live session, key and publisher, and payloads and attachments moved once.
    let answers = unsafe {
        let session = z_session_loan(&**node);
        let key = z_view_keyexpr_loan(&key);
        let publisher = z_publisher_loan(publisher);
        let mut put: z_put_options_t = std::mem::zeroed();
        z_put_options_default(&mut put);
        put.attachment = z_bytes_move(attachment);
        let mut publisher_put: z_publisher_put_options_t = std::mem::zeroed();
        z_publisher_put_options_default(&mut publisher_put);
        publisher_put.attachment = z_bytes_move(published_attachment);
        [
            z_put(session, key, z_bytes_move(payload), &put),
            z_delete(session, key, std::ptr::null()),
            z_publisher_put(publisher, z_bytes_move(published), &publisher_put),
            z_publisher_delete(publisher, std::ptr::null()),
        ]
    };
    for (at, left) in moved.iter().enumerate() {
        // SAFETY: a live value of this frame.
        let held = unsafe { z_internal_bytes_check(left) };
        assert!(
            !held,
            "moved argument {at} is left to the program: {answers:?}"
        );
    }
    answers
}

/// What each get of a program answers on `node`, each of whose closures adds its drop to
/// `drops`: a get and, where the build has one, a liveliness get.
#[cfg(feature = "query")]
fn gets(node: &Node, key: &CStr, drops: &AtomicUsize) -> Vec<i8> {
    let closure = || {
        // SAFETY: a live value of this frame; the context outlives the drop.
        unsafe {
            let mut closure: wz_capi_pico::z_owned_closure_reply_t = std::mem::zeroed();
            assert_eq!(
                wz_capi_pico::z_closure_reply(
                    &mut closure,
                    None,
                    Some(count_drop),
                    std::ptr::from_ref(drops).cast_mut().cast(),
                ),
                Z_OK
            );
            closure
        }
    };
    let key = view(key);
    // SAFETY: a live session and key, and closures moved once.
    unsafe {
        let session = z_session_loan(&**node);
        let key = z_view_keyexpr_loan(&key);
        vec![
            wz_capi_pico::z_get(
                session,
                key,
                std::ptr::null(),
                wz_capi_pico::z_closure_reply_move(&mut closure()),
                std::ptr::null_mut(),
            ),
            #[cfg(feature = "liveliness-get")]
            wz_capi_pico::liveliness::z_liveliness_get(
                session,
                key,
                wz_capi_pico::z_closure_reply_move(&mut closure()),
                std::ptr::null_mut(),
            ),
        ]
    }
}

/// The close options over the `count` elements at `declarations`.
fn close_options(declarations: *mut zext_declaration_t, count: usize) -> zext_close_options_t {
    // SAFETY: a struct of plain fields, which the door's default then fills to its size.
    let mut ext: zext_close_options_t = unsafe { std::mem::zeroed() };
    ext.struct_size = std::mem::size_of::<zext_close_options_t>();
    // SAFETY: `ext` is a live value of this frame, its size stated as a program states it.
    unsafe { zext_close_options_default(&mut ext) };
    ext.declarations = declarations;
    ext.count = count;
    ext
}

/// Close `node` through `zext_close` with `ext`: what the close answered.
fn close_with(world: &World, node: &mut Node, ext: *const zext_close_options_t) -> i8 {
    // SAFETY: `ext` is null or options whose declarations are live for the call.
    unsafe { world.close_through(node, |session| zext_close(session, std::ptr::null(), ext)) }
}

/// A config of `streams` that dials [`Streams::LOCATOR`].
fn dialling(streams: &Arc<Streams>) -> z_owned_config_t {
    // SAFETY: `config` is a live value of this frame.
    unsafe {
        let mut config: z_owned_config_t = std::mem::zeroed();
        assert_eq!(z_config_default(&mut config), Z_OK);
        streams.carry(&mut config);
        assert_eq!(
            wz_capi_pico::zp_config_insert(
                wz_capi_pico::z_config_loan_mut(&mut config),
                wz_capi_pico::Z_CONFIG_CONNECT_KEY,
                Streams::LOCATOR.as_ptr()
            ),
            Z_OK
        );
        config
    }
}

/// Skip the zenoh int at the start of `bytes`: what follows it.
fn after_zint(bytes: &[u8]) -> &[u8] {
    let len = bytes
        .iter()
        .position(|byte| byte & 0x80 == 0)
        .map_or(bytes.len(), |at| at + 1);
    &bytes[len..]
}

/// Skip the chain of extensions at the start of `bytes`: what follows its last.
fn after_extensions(mut bytes: &[u8]) -> &[u8] {
    while let [header, rest @ ..] = bytes {
        bytes = match (header >> 5) & 0x3 {
            1 => after_zint(rest),
            2 => {
                let body = after_zint(rest);
                let mut len = 0usize;
                for (at, byte) in rest.iter().take(rest.len() - body.len()).enumerate() {
                    len |= usize::from(byte & 0x7f) << (7 * at);
                }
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

/// The kind of each key expression and subscriber declaration and retraction, and of each queryable's
/// and token's declaration, the bytes a stream's sender handed carry, in order: its batches
/// one after the other, each behind its length in two bytes, little-endian, and each frame's
/// network messages decoded by the session core. A batch of no frame (the handshake's, a
/// keep-alive's, the close's) declares nothing.
fn declarations_in(bytes: &[u8]) -> Vec<&'static str> {
    use wz_codecs::declare::DeclareOwnedVariant as B;
    use wz_session_core::network_message::{parse_frame_payload, NetworkMessage};
    let mut kinds = Vec::new();
    let mut rest = bytes;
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
        let mut payload = after_zint(body);
        if header & 0x80 != 0 {
            payload = after_extensions(payload);
        }
        let messages = parse_frame_payload(payload).expect("a frame the session wrote");
        for message in messages {
            let NetworkMessage::Declare(declare) = message else {
                continue;
            };
            kinds.push(match &declare.body {
                B::CodecZenohDeclKexpr(_) => "keyexpr",
                B::CodecZenohUndeclKexpr(_) => "undeclare-keyexpr",
                B::CodecZenohDeclSubscriber(_) => "subscriber",
                B::CodecZenohUndeclSubscriber(_) => "undeclare-subscriber",
                B::CodecZenohDeclQueryable(_) => "queryable",
                B::CodecZenohDeclToken(_) => "token",
                // A Final or another kind's: none the tests read.
                _ => continue,
            });
        }
    }
    kinds
}

/// The kind of each declaration the recorded transport of `streams` was handed on its links, in
/// order ([`declarations_in`]).
fn declarations_handed(streams: &Streams) -> Vec<&'static str> {
    let mut bytes = Vec::new();
    for (_, handed) in streams.handed() {
        if let Handed::Bytes(sent) = handed {
            bytes.extend_from_slice(&sent);
        }
    }
    declarations_in(&bytes)
}

/// A session that dials a listener with a subscriber `zext_open` declared, the subscriber's
/// key told the listener: the dialler, the listener, the subscriber's handle and the
/// declarations, whose closure counts its drops in `drops`.
///
/// # Safety
/// `key` is a live loan, `closure` and `sub` live values that outlive the session.
unsafe fn dialler_with_a_subscriber(
    world: &World,
    streams: &Arc<Streams>,
    key: *const z_loaned_keyexpr_t,
    closure: &mut z_owned_closure_sample_t,
    sub: *mut z_owned_subscriber_t,
) -> (Node, Node, [zext_declaration_t; 1]) {
    // SAFETY: a fresh config, which the open consumes.
    let listener = unsafe { streams.open_listening(world, &mut listening_config()) };
    streams.record_next();
    let mut declarations = [subscriber(ZEXT_DECLARE_SUBSCRIBER, key, closure, sub)];
    // SAFETY: the element is live, of the kind it names.
    let dialler = unsafe {
        open_with(
            world,
            &mut dialling(streams),
            declarations.as_mut_ptr(),
            declarations.len(),
        )
    }
    .expect("the dialler opens");
    world.until("the listener to be told the subscriber", || {
        declarations_handed(streams).contains(&"subscriber")
    });
    (dialler, listener, declarations)
}

/// A config at its defaults, for [`Streams::open_listening`], which gives it its transport and
/// its locator.
fn listening_config() -> z_owned_config_t {
    // SAFETY: `config` is a live value of this frame.
    unsafe {
        let mut config: z_owned_config_t = std::mem::zeroed();
        assert_eq!(z_config_default(&mut config), Z_OK);
        config
    }
}

/// `zext_close` of a session whose subscriber alone holds the key it declared for it tells the
/// peer the subscriber's retraction and not the key's: the close that follows takes the key with
/// the link, as upstream's close sends no key's retraction. The CONTROL is what the open told,
/// the key's declaration before the subscriber's. Turned red by a close whose undeclarations
/// retract the keys their entities held last (`begin_close_undeclarations` in `zext_close`,
/// read by `release_keyexpr` in the session's tables).
#[test]
fn a_close_retracts_its_entities_and_leaves_their_keys_to_the_close() {
    let _program = crate::programs::admit();
    let (world, streams) = (World::new(), Streams::new());
    let key = view(c"demo/od/keys");
    let drops = AtomicUsize::new(0);
    // SAFETY: every pointer is to a live value of this frame, of the kind its element names.
    unsafe {
        let key = z_view_keyexpr_loan(&key);
        let mut closure = counted_closure(&drops);
        let mut sub: z_owned_subscriber_t = std::mem::zeroed();
        let (mut dialler, listener, mut declarations) =
            dialler_with_a_subscriber(&world, &streams, key, &mut closure, &mut sub);
        assert_eq!(
            declarations_handed(&streams),
            ["keyexpr", "subscriber"],
            "CONTROL: the key told before the subscriber"
        );
        let ext = close_options(declarations.as_mut_ptr(), declarations.len());
        assert_eq!(close_with(&world, &mut dialler, &ext), Z_OK);
        assert_eq!(
            declarations_handed(&streams),
            ["keyexpr", "subscriber", "undeclare-subscriber"],
            "the subscriber's retraction and no key's"
        );
        World::release(dialler);
        world.close(listener);
    }
}

/// A subscriber the program undeclares before `z_close` takes the key it held last with it: the
/// key's retraction follows the subscriber's, as under `declared-key-retire` `at-undeclare`.
/// Turned red by a close's mark that reaches an undeclaration no close made.
#[test]
fn an_undeclaration_before_the_close_retracts_the_key_its_entity_held_last() {
    let _program = crate::programs::admit();
    let (world, streams) = (World::new(), Streams::new());
    let key = view(c"demo/od/keys");
    let drops = AtomicUsize::new(0);
    // SAFETY: every pointer is to a live value of this frame, of the kind its element names.
    unsafe {
        let key = z_view_keyexpr_loan(&key);
        let mut closure = counted_closure(&drops);
        let mut sub: z_owned_subscriber_t = std::mem::zeroed();
        let (mut dialler, listener, _declarations) =
            dialler_with_a_subscriber(&world, &streams, key, &mut closure, &mut sub);
        assert_eq!(
            wz_capi_pico::z_undeclare_subscriber(wz_capi_pico::z_subscriber_move(&mut sub)),
            Z_OK
        );
        world.until("the listener to be told the key went", || {
            declarations_handed(&streams).contains(&"undeclare-keyexpr")
        });
        assert_eq!(close_with(&world, &mut dialler, std::ptr::null()), Z_OK);
        assert_eq!(
            declarations_handed(&streams),
            [
                "keyexpr",
                "subscriber",
                "undeclare-subscriber",
                "undeclare-keyexpr"
            ]
        );
        World::release(dialler);
        world.close(listener);
    }
}

/// A subscriber and a publisher are declared into a session before its listener is bound,
/// the open answers `Z_OK` with both handles written, and the close undeclares both, leaves
/// their handles null, drops the subscriber's closure once and closes the session. A close whose
/// elements hold a member this library does not have undeclares nothing. Turned red by an open that
/// writes no handle, a close that leaves an entity standing, or one that passes over the member.
#[test]
fn a_session_opens_and_closes_with_its_declarations() {
    let _program = crate::programs::admit();
    let (world, streams) = (World::new(), Streams::new());
    let key = view(c"demo/od/open");
    let drops = AtomicUsize::new(0);
    // SAFETY: every pointer is to a live value of this frame, of the kind its element names.
    unsafe {
        let key = z_view_keyexpr_loan(&key);
        let mut closure = counted_closure(&drops);
        let mut sub: z_owned_subscriber_t = std::mem::zeroed();
        let mut publ: z_owned_publisher_t = std::mem::zeroed();
        let mut declarations = [
            subscriber(ZEXT_DECLARE_SUBSCRIBER, key, &mut closure, &mut sub),
            publisher(key, &mut publ),
        ];
        let mut config = listening(&streams, Streams::LOCATOR);
        let mut session = open_with(
            &world,
            &mut config,
            declarations.as_mut_ptr(),
            declarations.len(),
        )
        .expect("the session opens");
        assert!(z_internal_subscriber_check(&sub), "the subscriber's handle");
        assert!(z_internal_publisher_check(&publ), "the publisher's handle");
        assert_eq!(
            drops.load(Ordering::SeqCst),
            0,
            "CONTROL: the closure is held"
        );

        // The program's struct is longer than this library's and it sets a byte past it.
        #[repr(C)]
        struct Wider {
            base: zext_declaration_t,
            later: [usize; 2],
        }
        let mut wider = declarations.map(|mut base| {
            base.struct_size = std::mem::size_of::<Wider>();
            Wider {
                base,
                later: [0, 0],
            }
        });
        wider[1].later[1] = 1;
        assert_eq!(wider[1].later, [0, 1]);
        let ext = close_options(wider.as_mut_ptr().cast(), wider.len());
        assert_eq!(close_with(&world, &mut session, &ext), ZEXT_ERR_UNSUPPORTED);
        assert!(
            z_internal_subscriber_check(&sub) && z_internal_publisher_check(&publ),
            "nothing is undeclared"
        );

        let ext = close_options(declarations.as_mut_ptr(), declarations.len());
        assert_eq!(close_with(&world, &mut session, &ext), Z_OK);
        assert!(!z_internal_subscriber_check(&sub));
        assert!(!z_internal_publisher_check(&publ));
        assert_eq!(drops.load(Ordering::SeqCst), 1, "the closure, once");
        World::release(session);
    }
}

/// A session left prepared takes a declaration and a key and refuses every write and every get
/// `ZEXT_ERR_SESSION_NOT_STARTED`, sending nothing, consuming each write's payload and attachment
/// and dropping each get's closure once; started, it takes the same writes; and closed before its
/// start it answers as a closed session does. The CONTROL is the started session. Turned red by a
/// write or a get of a prepared session answered `Z_OK`, which nothing sends then or later, or by
/// a refusal that leaves what it was moved to the program, which gave it away.
#[test]
fn a_session_not_started_refuses_every_write_and_get() {
    let _program = crate::programs::admit();
    let (world, streams) = (World::new(), Streams::new());
    let key = c"demo/od/prepared";
    // SAFETY: every pointer is to a live value of this frame.
    unsafe {
        for starts in [true, false] {
            let mut node = prepared(&world, &streams);
            let mut publ: z_owned_publisher_t = std::mem::zeroed();
            let viewed = view(key);
            assert_eq!(
                z_declare_publisher(
                    z_session_loan(&*node),
                    &mut publ,
                    z_view_keyexpr_loan(&viewed),
                    std::ptr::null(),
                ),
                Z_OK,
                "a prepared session takes a declaration"
            );
            assert_eq!(
                writes(&node, key, &publ),
                [ZEXT_ERR_SESSION_NOT_STARTED; 4],
                "each write"
            );
            #[cfg(feature = "query")]
            {
                let drops = AtomicUsize::new(0);
                let answers = gets(&node, key, &drops);
                assert!(
                    answers.iter().all(|at| *at == ZEXT_ERR_SESSION_NOT_STARTED),
                    "each get: {answers:?}"
                );
                assert_eq!(
                    drops.load(Ordering::SeqCst),
                    answers.len(),
                    "each get's closure, once"
                );
            }
            if starts {
                assert_eq!(zext_session_start(z_session_loan(&*node)), Z_OK);
                assert_eq!(writes(&node, key, &publ), [Z_OK; 4], "CONTROL: started");
            }
            assert_eq!(z_undeclare_publisher(z_publisher_move(&mut publ)), Z_OK);
            assert_eq!(world.close_keeping(&mut node), Z_OK);
            let session = z_session_loan(&*node);
            assert_ne!(
                z_delete(session, z_view_keyexpr_loan(&viewed), std::ptr::null()),
                ZEXT_ERR_SESSION_NOT_STARTED,
                "a closed session is closed, started or not"
            );
            World::release(node);
        }
    }
}

/// With no options, or options of no declaration, the doors are `z_open` and `z_close`: the
/// session opens and closes. Turned red by a NULL `ext` refused, or a count of 0 read as an
/// array.
#[test]
fn no_declaration_is_the_upstream_open_and_close() {
    let _program = crate::programs::admit();
    let (world, streams) = (World::new(), Streams::new());
    // SAFETY: every pointer is null or to a live value of this frame.
    unsafe {
        let mut config = listening(&streams, Streams::LOCATOR);
        let mut session = world
            .open_through(&mut config, |session, moved| {
                zext_open(session, moved, std::ptr::null(), std::ptr::null())
            })
            .expect("a NULL ext is no declaration");
        assert_eq!(close_with(&world, &mut session, std::ptr::null()), Z_OK);
        assert!(z_session_is_closed(z_session_loan(&*session)));
        World::release(session);

        let mut config = listening(&streams, Streams::LOCATOR);
        let mut session = open_with(&world, &mut config, std::ptr::null_mut(), 0)
            .expect("a count of 0 is no declaration");
        let ext = close_options(std::ptr::null_mut(), 0);
        assert_eq!(close_with(&world, &mut session, &ext), Z_OK);
        assert!(z_session_is_closed(z_session_loan(&*session)));
        World::release(session);
    }
}

/// Under `ZEXT_CLOSE_KEEP_OPEN` the first step that fails stops the close: a subscriber of a
/// session closed under it, undone first, answers `Z_ERR_SESSION_CLOSED` and is left null,
/// the subscriber before it stays declared with its closure held, and the session stays open;
/// a second call with the same array passes over the null handle and closes. Turned red by a
/// failed step that goes on to the close, or a resume that stops at a null handle.
#[test]
fn keep_open_stops_at_a_failed_step_and_a_second_call_goes_on() {
    let _program = crate::programs::admit();
    let (world, streams) = (World::new(), Streams::new());
    let key = view(c"demo/od/keep");
    let (kept_drops, gone_drops) = (AtomicUsize::new(0), AtomicUsize::new(0));
    // SAFETY: every pointer is to a live value of this frame, of the kind its element names.
    unsafe {
        let key = z_view_keyexpr_loan(&key);
        let mut kept_closure = counted_closure(&kept_drops);
        let mut gone_closure = counted_closure(&gone_drops);
        let mut kept: z_owned_subscriber_t = std::mem::zeroed();
        let mut gone: z_owned_subscriber_t = std::mem::zeroed();
        let mut declarations = [
            subscriber(ZEXT_DECLARE_SUBSCRIBER, key, &mut kept_closure, &mut kept),
            subscriber(ZEXT_DECLARE_SUBSCRIBER, key, &mut gone_closure, &mut gone),
        ];
        let [mut session, mut other] = [(7447, 0), (7448, 1)].map(|(port, at)| {
            let mut config = listening(&streams, &Streams::at(port));
            open_with(&world, &mut config, declarations.as_mut_ptr().add(at), 1)
                .expect("each session opens with one subscriber")
        });
        assert_eq!(world.close_keeping(&mut other), Z_OK);
        let mut ext = close_options(declarations.as_mut_ptr(), declarations.len());
        ext.on_failure = ZEXT_CLOSE_KEEP_OPEN;
        assert_eq!(
            close_with(&world, &mut session, &ext),
            Z_ERR_SESSION_CLOSED,
            "the step on the closed session's subscriber"
        );
        assert!(!z_internal_subscriber_check(&gone), "its handle let go");
        assert!(
            z_internal_subscriber_check(&kept),
            "the step before it not made"
        );
        assert_eq!(kept_drops.load(Ordering::SeqCst), 0, "its closure held");
        assert!(
            !z_session_is_closed(z_session_loan(&*session)),
            "the session open"
        );
        assert_eq!(
            close_with(&world, &mut session, &ext),
            Z_OK,
            "the second call goes on"
        );
        assert!(!z_internal_subscriber_check(&kept));
        assert_eq!(kept_drops.load(Ordering::SeqCst), 1, "its closure, once");
        assert!(z_session_is_closed(z_session_loan(&*session)));
        World::release(session);
        World::release(other);
    }
}

/// Under `ZEXT_CLOSE_STAY_CLOSING` with a deadline, which waits for the session's threads, a step
/// that fails stops the close with the session closing: the answer is that step's, the elements
/// before it are declared still and every write is refused as on a closed session, and the same
/// call goes on and closes. The CONTROL is the writes the open session takes. Turned red by a
/// failed step that leaves the session open, or a resume that stops at a null handle.
#[cfg(feature = "close-keep-closing")]
#[test]
fn stay_closing_with_a_deadline_stops_at_a_failed_step_and_a_second_call_goes_on() {
    let _program = crate::programs::admit();
    let (world, streams) = (World::new(), Streams::new());
    let text = c"demo/od/closing";
    let key = view(text);
    let (kept_drops, gone_drops) = (AtomicUsize::new(0), AtomicUsize::new(0));
    // SAFETY: every pointer is to a live value of this frame, of the kind its element names.
    unsafe {
        let key = z_view_keyexpr_loan(&key);
        let mut kept_closure = counted_closure(&kept_drops);
        let mut gone_closure = counted_closure(&gone_drops);
        let mut kept: z_owned_subscriber_t = std::mem::zeroed();
        let mut gone: z_owned_subscriber_t = std::mem::zeroed();
        let mut declarations = [
            subscriber(ZEXT_DECLARE_SUBSCRIBER, key, &mut kept_closure, &mut kept),
            subscriber(ZEXT_DECLARE_SUBSCRIBER, key, &mut gone_closure, &mut gone),
        ];
        let [mut session, mut other] = [(7447, 0), (7448, 1)].map(|(port, at)| {
            let mut config = listening(&streams, &Streams::at(port));
            open_with(&world, &mut config, declarations.as_mut_ptr().add(at), 1)
                .expect("each session opens with one subscriber")
        });
        let mut publ: z_owned_publisher_t = std::mem::zeroed();
        assert_eq!(
            z_declare_publisher(z_session_loan(&*session), &mut publ, key, std::ptr::null()),
            Z_OK
        );
        assert_eq!(writes(&session, text, &publ), [Z_OK; 4], "CONTROL: open");
        assert_eq!(world.close_keeping(&mut other), Z_OK);
        let mut ext = close_options(declarations.as_mut_ptr(), declarations.len());
        ext.on_failure = wz_capi_pico::open_declared::ZEXT_CLOSE_STAY_CLOSING;
        ext.timeout_ms = wz_capi_pico::open_declared::ZEXT_CLOSE_WAIT_FOREVER;
        assert_eq!(
            close_with(&world, &mut session, &ext),
            Z_ERR_SESSION_CLOSED,
            "the step on the closed session's subscriber"
        );
        assert!(
            z_internal_subscriber_check(&kept),
            "the step before it not made"
        );
        assert_eq!(kept_drops.load(Ordering::SeqCst), 0, "its closure held");
        assert!(
            !z_session_is_closed(z_session_loan(&*session)),
            "not closed yet"
        );
        assert_eq!(
            writes(&session, text, &publ),
            [
                Z_ERR_SESSION_CLOSED,
                Z_ERR_SESSION_CLOSED,
                Z_ERR_SESSION_CLOSED,
                Z_ERR_SESSION_CLOSED
            ],
            "closing: each write as on a closed session"
        );
        assert_eq!(close_with(&world, &mut session, &ext), Z_OK, "it goes on");
        assert!(!z_internal_subscriber_check(&kept));
        assert_eq!(kept_drops.load(Ordering::SeqCst), 1, "its closure, once");
        assert!(z_session_is_closed(z_session_loan(&*session)));
        z_undeclare_publisher(z_publisher_move(&mut publ));
        World::release(session);
        World::release(other);
    }
}

/// A prepared session closed under `ZEXT_CLOSE_STAY_CLOSING` with a deadline is closed at once,
/// and not started after. Turned red by a close that waits for a start no one makes, or a start of
/// a session its close took.
#[cfg(feature = "close-keep-closing")]
#[test]
fn stay_closing_with_a_deadline_closes_a_prepared_session() {
    let _program = crate::programs::admit();
    let (world, streams) = (World::new(), Streams::new());
    let mut node = prepared(&world, &streams);
    let mut ext = close_options(std::ptr::null_mut(), 0);
    ext.on_failure = wz_capi_pico::open_declared::ZEXT_CLOSE_STAY_CLOSING;
    ext.timeout_ms = 1;
    assert_eq!(close_with(&world, &mut node, &ext), Z_OK);
    // SAFETY: a live session's loan.
    unsafe {
        assert!(z_session_is_closed(z_session_loan(&*node)));
        assert_eq!(
            zext_session_start(z_session_loan(&*node)),
            Z_ERR_SESSION_CLOSED
        );
    }
    World::release(node);
}

/// A report of `struct_size` bytes that holds what no close tells.
fn unwritten_report(struct_size: usize) -> zext_close_report_t {
    zext_close_report_t {
        struct_size,
        reserved_size: [0; 8 - std::mem::size_of::<usize>()],
        messages_never_left: u64::MAX,
        bytes_never_left: u64::MAX,
        bytes_unacknowledged: u64::MAX,
        state: u8::MAX,
        unacknowledged_untold: true,
        reserved: [0; 6],
    }
}

/// A close writes the report its options name whatever it answers once it took them: nothing told where
/// the session stands still (a NULL array refused, and a NULL session), and the numbers of the close
/// where it is over, which a second close tells again and one after a `z_close` tells of that one. One
/// whose size is short of the struct's base is refused with the session open and no byte of it written.
/// In a build without `link-facts` every report is refused so, with `ZEXT_ERR_UNSUPPORTED`. The
/// CONTROL is the session, open after each refusal. Turned red by a report left unwritten on a path
/// (`zext_close`), by one taken past a refusal (`report_asked`), or by numbers told for a session open.
#[test]
fn a_close_tells_in_its_report_what_it_left_and_nothing_where_the_session_stands() {
    let _program = crate::programs::admit();
    let (world, streams) = (World::new(), Streams::new());
    const SIZE: usize = std::mem::size_of::<zext_close_report_t>();
    let nothing = |state| zext_close_report_t {
        messages_never_left: 0,
        bytes_never_left: 0,
        bytes_unacknowledged: 0,
        state,
        unacknowledged_untold: false,
        ..unwritten_report(SIZE)
    };
    // SAFETY: every pointer is null or to a live value of this frame.
    unsafe {
        let mut config = listening(&streams, Streams::LOCATOR);
        let mut session =
            open_with(&world, &mut config, std::ptr::null_mut(), 0).expect("the session opens");
        let mut told = |count: usize, struct_size: usize| {
            let mut report = unwritten_report(struct_size);
            let mut ext = close_options(std::ptr::null_mut(), count);
            ext.report = &mut report;
            let answered = close_with(&world, &mut session, &ext);
            let closed = z_session_is_closed(z_session_loan(&*session));
            (answered, report, closed)
        };
        if !cfg!(feature = "link-facts") {
            let refused = (ZEXT_ERR_UNSUPPORTED, unwritten_report(SIZE), false);
            assert_eq!(told(0, SIZE), refused);
            assert_eq!(close_with(&world, &mut session, std::ptr::null()), Z_OK);
            World::release(session);
            return;
        }
        let short = (Z_EINVAL, unwritten_report(SIZE - 1), false);
        assert_eq!(told(0, SIZE - 1), short);
        let stands = (Z_ERR_NULL, nothing(ZEXT_CLOSE_REPORT_NONE), false);
        assert_eq!(told(1, SIZE), stands, "no array of a count of one");
        let over = (Z_OK, nothing(ZEXT_CLOSE_REPORT_OVER), true);
        assert_eq!(told(0, SIZE), over);
        assert_eq!(told(0, SIZE), over, "a closed session's, again");
        World::release(session);

        let mut config = listening(&streams, Streams::LOCATOR);
        let mut session =
            open_with(&world, &mut config, std::ptr::null_mut(), 0).expect("the session opens");
        assert_eq!(world.close_keeping(&mut session), Z_OK);
        let mut report = unwritten_report(SIZE);
        let mut ext = close_options(std::ptr::null_mut(), 0);
        ext.report = &mut report;
        assert_eq!(close_with(&world, &mut session, &ext), Z_OK);
        assert_eq!(report, nothing(ZEXT_CLOSE_REPORT_OVER), "a z_close's");
        World::release(session);

        report = unwritten_report(SIZE);
        ext.report = &mut report;
        assert_eq!(
            zext_close(std::ptr::null_mut(), std::ptr::null(), &ext),
            Z_ERR_NULL
        );
        assert_eq!(report, nothing(ZEXT_CLOSE_REPORT_NONE), "no session");
    }
}

/// A session that owes its program nothing is closed under `ZEXT_CLOSE_PENDING_REFUSE` as
/// `z_close` closes it, with no declaration as with one. Turned red by a reading that finds
/// something owed on a session that owes nothing, or a refusal of the close itself.
#[test]
fn refuse_pending_closes_a_session_that_owes_nothing() {
    let _program = crate::programs::admit();
    let (world, streams) = (World::new(), Streams::new());
    let key = view(c"demo/od/settled");
    // SAFETY: every pointer is to a live value of this frame, of the kind its element names.
    unsafe {
        let key = z_view_keyexpr_loan(&key);
        for count in [0, 1] {
            let mut publ: z_owned_publisher_t = std::mem::zeroed();
            let mut declarations = [publisher(key, &mut publ)];
            let mut config = listening(&streams, Streams::LOCATOR);
            let mut session = open_with(&world, &mut config, declarations.as_mut_ptr(), count)
                .expect("the session opens");
            let mut ext = close_options(declarations.as_mut_ptr(), count);
            ext.pending = ZEXT_CLOSE_PENDING_REFUSE;
            assert_eq!(
                close_with(&world, &mut session, &ext),
                Z_OK,
                "count {count}"
            );
            assert!(z_session_is_closed(z_session_loan(&*session)));
            assert!(!z_internal_publisher_check(&publ));
            World::release(session);
        }
    }
}

/// A dialler of `streams` that declares two subscribers, a publisher and, where the build has them, a
/// queryable and a token, as its open's declarations (`by_array`) or each through its kind's door once
/// the open left it prepared, and is then started: what its peer was told, by kind, in order. Its
/// closures add their drops to `drops`; the publisher then puts, and each entity is undeclared before
/// the close.
fn told_by_a_dialler(by_array: bool, drops: &AtomicUsize) -> Vec<&'static str> {
    let (world, streams) = (World::new(), Streams::new());
    let keys = [
        c"demo/od/kinds/wild/*",
        c"demo/od/kinds/plain",
        c"demo/od/kinds/put",
        c"demo/od/kinds/ask/**",
        c"demo/od/kinds/token",
    ]
    .map(view);
    // SAFETY: every pointer is to a live value of this frame, of the kind its element or its door
    // names, and each closure is moved once.
    unsafe {
        let keys: Vec<*const z_loaned_keyexpr_t> =
            keys.iter().map(|key| z_view_keyexpr_loan(key)).collect();
        let listener = streams.open_listening(&world, &mut listening_config());
        streams.record_next();
        let mut closures = [counted_closure(drops), counted_closure(drops)];
        let mut subs: [z_owned_subscriber_t; 2] = std::mem::zeroed();
        let mut publ: z_owned_publisher_t = std::mem::zeroed();
        let [first, second] = &mut subs;
        let [for_first, for_second] = &mut closures;
        #[cfg(feature = "queryable")]
        let (mut queryable, mut answers): (
            wz_capi_pico::z_owned_queryable_t,
            wz_capi_pico::z_owned_closure_query_t,
        ) = std::mem::zeroed();
        #[cfg(feature = "queryable")]
        assert_eq!(
            wz_capi_pico::z_closure_query(
                &mut answers,
                None,
                Some(count_drop),
                std::ptr::from_ref(drops).cast_mut().cast(),
            ),
            Z_OK
        );
        #[cfg(feature = "liveliness")]
        let mut token: wz_capi_pico::liveliness::z_owned_liveliness_token_t = std::mem::zeroed();

        let mut declarations = Vec::new();
        if by_array {
            declarations.push(subscriber(
                ZEXT_DECLARE_SUBSCRIBER,
                keys[0],
                for_first,
                first,
            ));
            declarations.push(subscriber(
                ZEXT_DECLARE_SUBSCRIBER,
                keys[1],
                for_second,
                second,
            ));
            declarations.push(publisher(keys[2], &mut publ));
            #[cfg(feature = "queryable")]
            {
                let mut element = publisher(keys[3], std::ptr::null_mut());
                element.kind = wz_capi_pico::open_declared::ZEXT_DECLARE_QUERYABLE;
                element.data = zext_declaration_data_t {
                    queryable: wz_capi_pico::open_declared::zext_declaration_queryable_t {
                        callback: wz_capi_pico::z_closure_query_move(&mut answers),
                        options: std::ptr::null(),
                        entity: &mut queryable,
                    },
                };
                declarations.push(element);
            }
            #[cfg(feature = "liveliness")]
            {
                let mut element = publisher(keys[4], std::ptr::null_mut());
                element.kind = wz_capi_pico::open_declared::ZEXT_DECLARE_TOKEN;
                element.data = zext_declaration_data_t {
                    token: wz_capi_pico::open_declared::zext_declaration_token_t {
                        options: std::ptr::null(),
                        entity: &mut token,
                    },
                };
                declarations.push(element);
            }
        }
        let mut ext: zext_open_options_t = std::mem::zeroed();
        ext.struct_size = std::mem::size_of::<zext_open_options_t>();
        zext_open_options_default(&mut ext);
        ext.start = ZEXT_OPEN_START_LATER;
        ext.count = declarations.len();
        if by_array {
            ext.declarations = declarations.as_mut_ptr();
        }
        let mut dialler = world
            .open_through(&mut dialling(&streams), |session, moved| {
                zext_open(session, moved, std::ptr::null(), &ext)
            })
            .expect("the dialler is prepared");
        if !by_array {
            let session = z_session_loan(&*dialler);
            let none = std::ptr::null();
            for (sub, key, closure) in [(first, keys[0], for_first), (second, keys[1], for_second)]
            {
                let closure = z_closure_sample_move(closure);
                assert_eq!(
                    wz_capi_pico::z_declare_subscriber(session, sub, key, closure, none),
                    Z_OK
                );
            }
            assert_eq!(
                z_declare_publisher(session, &mut publ, keys[2], std::ptr::null()),
                Z_OK
            );
            #[cfg(feature = "queryable")]
            assert_eq!(
                wz_capi_pico::z_declare_queryable(
                    session,
                    &mut queryable,
                    keys[3],
                    wz_capi_pico::z_closure_query_move(&mut answers),
                    std::ptr::null(),
                ),
                Z_OK
            );
            #[cfg(feature = "liveliness")]
            assert_eq!(
                wz_capi_pico::liveliness::z_liveliness_declare_token(
                    session,
                    &mut token,
                    keys[4],
                    std::ptr::null(),
                ),
                Z_OK
            );
        }
        assert!(declarations_handed(&streams).is_empty(), "nothing told yet");
        assert_eq!(drops.load(Ordering::SeqCst), 0, "every closure held");
        assert_eq!(zext_session_start(z_session_loan(&*dialler)), Z_OK);
        let last = if cfg!(feature = "liveliness") {
            "token"
        } else if cfg!(feature = "queryable") {
            "queryable"
        } else {
            "subscriber"
        };
        world.until("the listener to be told every kind", || {
            let told = declarations_handed(&streams);
            told.iter().filter(|kind| **kind == "subscriber").count() == 2 && told.contains(&last)
        });
        let told = declarations_handed(&streams);
        assert_eq!(writes(&dialler, c"demo/od/kinds/put", &publ), [Z_OK; 4]);

        #[cfg(feature = "liveliness")]
        assert_eq!(
            wz_capi_pico::liveliness::z_liveliness_undeclare_token(
                wz_capi_pico::liveliness::z_liveliness_token_move(&mut token)
            ),
            Z_OK
        );
        #[cfg(feature = "queryable")]
        assert_eq!(
            wz_capi_pico::z_undeclare_queryable(wz_capi_pico::z_queryable_move(&mut queryable)),
            Z_OK
        );
        assert_eq!(z_undeclare_publisher(z_publisher_move(&mut publ)), Z_OK);
        for sub in &mut subs {
            assert_eq!(
                wz_capi_pico::z_undeclare_subscriber(wz_capi_pico::z_subscriber_move(sub)),
                Z_OK
            );
        }
        assert_eq!(close_with(&world, &mut dialler, std::ptr::null()), Z_OK);
        World::release(dialler);
        world.close(listener);
        told
    }
}

/// Every kind an open declares is declared as its kind's door declares it: the peer is told the same
/// kinds, keys declared before them among them, in the same order, and each handle written is one its
/// kind's doors take. The CONTROL is the same entities declared through their doors into a session
/// left prepared. Turned red by a kind whose key rule, order or handle the open states by itself.
#[test]
fn an_opens_declarations_tell_the_peer_what_the_doors_would() {
    let _program = crate::programs::admit();
    let (by_doors, by_array) = (AtomicUsize::new(0), AtomicUsize::new(0));
    let control = told_by_a_dialler(false, &by_doors);
    assert!(control.contains(&"keyexpr"), "CONTROL: keys are declared");
    assert_eq!(told_by_a_dialler(true, &by_array), control);
    let closures = 2 + usize::from(cfg!(feature = "queryable"));
    assert_eq!(by_doors.load(Ordering::SeqCst), closures, "CONTROL");
    assert_eq!(by_array.load(Ordering::SeqCst), closures, "each once");
}

/// An element its declaration refuses ends the open by the code its kind's door answers, with no
/// session written: the elements before it undone, their closures and those after it dropped once and
/// every handle left null. The CONTROL is the door's own refusal of the same options. Turned red by a
/// refusal that leaves the declared element's handle written, or an element past it unforgone.
#[test]
fn a_refused_element_undoes_those_before_it_and_answers_its_doors_code() {
    let _program = crate::programs::admit();
    let (world, streams) = (World::new(), Streams::new());
    let key = view(c"demo/od/element");
    let drops = AtomicUsize::new(0);
    // SAFETY: every pointer is to a live value of this frame, of the kind its element names.
    unsafe {
        let key = z_view_keyexpr_loan(&key);
        let mut options: wz_capi_pico::z_publisher_options_t = std::mem::zeroed();
        wz_capi_pico::z_publisher_options_default(&mut options);
        options.congestion_control = 99;
        let mut publ: z_owned_publisher_t = std::mem::zeroed();
        let node = prepared(&world, &streams);
        let refused = z_declare_publisher(z_session_loan(&*node), &mut publ, key, &options);
        assert_ne!(refused, Z_OK, "CONTROL: the door refuses the options");
        world.close(node);

        let mut closures = [counted_closure(&drops), counted_closure(&drops)];
        let [for_first, for_last] = &mut closures;
        let mut first: z_owned_subscriber_t = std::mem::zeroed();
        let mut last: z_owned_subscriber_t = std::mem::zeroed();
        let mut bad = publisher(key, &mut publ);
        bad.data = zext_declaration_data_t {
            publisher: zext_declaration_publisher_t {
                options: &options,
                entity: &mut publ,
            },
        };
        let mut declarations = [
            subscriber(ZEXT_DECLARE_SUBSCRIBER, key, for_first, &mut first),
            bad,
            subscriber(ZEXT_DECLARE_SUBSCRIBER, key, for_last, &mut last),
        ];
        let mut config = listening(&streams, Streams::LOCATOR);
        assert_eq!(
            open_with(&world, &mut config, declarations.as_mut_ptr(), 3).err(),
            Some(refused)
        );
        assert!(!z_internal_subscriber_check(&first), "undone");
        assert!(!z_internal_publisher_check(&publ), "refused");
        assert!(!z_internal_subscriber_check(&last), "never declared");
        assert_eq!(drops.load(Ordering::SeqCst), 2, "each closure, once");
    }
}

/// A listener whose locator another session holds is refused once the declarations are in: the
/// open answers what `z_open` answers for the same config, the declarations are undone, their
/// handles left null and their closures dropped once, and no session is written. The CONTROL is
/// `z_open` of the same config. Turned red by a refusal of the links that leaves a declaration
/// standing or a closure undropped.
#[test]
fn links_refused_after_the_declarations_undo_them() {
    let _program = crate::programs::admit();
    let (world, streams) = (World::new(), Streams::new());
    let key = view(c"demo/od/refused");
    let drops = AtomicUsize::new(0);
    // SAFETY: every pointer is to a live value of this frame, of the kind its element names.
    unsafe {
        let taken = world
            .open(&mut listening(&streams, Streams::LOCATOR))
            .expect("the session that holds the locator");
        let refused = world
            .open(&mut listening(&streams, Streams::LOCATOR))
            .err()
            .expect("CONTROL: the locator is held");

        let key = z_view_keyexpr_loan(&key);
        let mut closure = counted_closure(&drops);
        let mut sub: z_owned_subscriber_t = std::mem::zeroed();
        let mut declarations = [subscriber(
            ZEXT_DECLARE_SUBSCRIBER,
            key,
            &mut closure,
            &mut sub,
        )];
        let mut config = listening(&streams, Streams::LOCATOR);
        assert_eq!(
            open_with(&world, &mut config, declarations.as_mut_ptr(), 1).err(),
            Some(refused)
        );
        assert!(!z_internal_subscriber_check(&sub));
        assert_eq!(drops.load(Ordering::SeqCst), 1, "the closure, once");
        world.close(taken);
    }
}

/// Where a session `zext_open` left prepared is in its life, as `zext_session_get_state` reads it:
/// prepared until `zext_session_start`, open after, closed after its close, and owing its program
/// nothing throughout. The CONTROL is the reading of a session opened at once, open. Turned red by
/// a prepared session read as open, or a started one read as still prepared.
#[cfg(feature = "session-state")]
#[test]
fn the_state_reads_a_prepared_session_prepared_until_its_start() {
    use wz_capi_pico::open_declared::{zext_session_start, ZEXT_OPEN_START_LATER};
    use wz_capi_pico::session_state::{
        ZEXT_SESSION_CLOSED, ZEXT_SESSION_OPEN, ZEXT_SESSION_PREPARED,
    };
    let _program = crate::programs::admit();
    let (world, streams) = (World::new(), Streams::new());
    // SAFETY: every pointer is null or to a live value of this frame.
    unsafe {
        let mut config = listening(&streams, &Streams::at(7447));
        let mut at_once = open_with(&world, &mut config, std::ptr::null_mut(), 0)
            .expect("a session opened at once");
        assert_eq!(
            state_of(&at_once),
            (Z_OK, ZEXT_SESSION_OPEN, false),
            "CONTROL: open with its open"
        );
        assert_eq!(world.close_keeping(&mut at_once), Z_OK);
        World::release(at_once);

        let mut ext: zext_open_options_t = std::mem::zeroed();
        ext.struct_size = std::mem::size_of::<zext_open_options_t>();
        zext_open_options_default(&mut ext);
        ext.start = ZEXT_OPEN_START_LATER;
        let mut config = listening(&streams, &Streams::at(7448));
        let mut prepared = world
            .open_through(&mut config, |session, moved| {
                zext_open(session, moved, std::ptr::null(), &ext)
            })
            .expect("a prepared session opens");
        assert_eq!(state_of(&prepared), (Z_OK, ZEXT_SESSION_PREPARED, false));
        assert_eq!(zext_session_start(z_session_loan(&*prepared)), Z_OK);
        assert_eq!(state_of(&prepared), (Z_OK, ZEXT_SESSION_OPEN, false));
        assert_eq!(close_with(&world, &mut prepared, std::ptr::null()), Z_OK);
        assert_eq!(state_of(&prepared), (Z_OK, ZEXT_SESSION_CLOSED, false));
        World::release(prepared);
    }
}

/// Under `ZEXT_CLOSE_STAY_CLOSING` the session is marked closing before the first step, and the
/// first step that fails stops the close with the session left closing: the step before it not
/// made, a declaration on the session refused with its handle left null, and a second call with
/// the same array closes. The CONTROL is the session's state before the close, open. Turned red
/// by a failed step that goes on to the close, a stop that leaves the session open, or a closing
/// session that takes a declaration.
#[cfg(feature = "session-state")]
#[test]
fn stay_closing_leaves_a_stopped_close_closing_and_a_second_call_closes() {
    use wz_capi_pico::open_declared::ZEXT_CLOSE_STAY_CLOSING;
    use wz_capi_pico::session_state::{
        ZEXT_SESSION_CLOSED, ZEXT_SESSION_CLOSING, ZEXT_SESSION_OPEN,
    };
    use wz_capi_pico::z_declare_subscriber;
    let _program = crate::programs::admit();
    let (world, streams) = (World::new(), Streams::new());
    let key = view(c"demo/od/closing");
    let (kept_drops, gone_drops, late_drops) = (
        AtomicUsize::new(0),
        AtomicUsize::new(0),
        AtomicUsize::new(0),
    );
    // SAFETY: every pointer is to a live value of this frame, of the kind its element names.
    unsafe {
        let key = z_view_keyexpr_loan(&key);
        let mut kept_closure = counted_closure(&kept_drops);
        let mut gone_closure = counted_closure(&gone_drops);
        let mut kept: z_owned_subscriber_t = std::mem::zeroed();
        let mut gone: z_owned_subscriber_t = std::mem::zeroed();
        let mut declarations = [
            subscriber(ZEXT_DECLARE_SUBSCRIBER, key, &mut kept_closure, &mut kept),
            subscriber(ZEXT_DECLARE_SUBSCRIBER, key, &mut gone_closure, &mut gone),
        ];
        let [mut session, mut other] = [(7447, 0), (7448, 1)].map(|(port, at)| {
            let mut config = listening(&streams, &Streams::at(port));
            open_with(&world, &mut config, declarations.as_mut_ptr().add(at), 1)
                .expect("each session opens with one subscriber")
        });
        assert_eq!(
            state_of(&session).1,
            ZEXT_SESSION_OPEN,
            "CONTROL: open before the close"
        );
        assert_eq!(world.close_keeping(&mut other), Z_OK);
        let mut ext = close_options(declarations.as_mut_ptr(), declarations.len());
        ext.on_failure = ZEXT_CLOSE_STAY_CLOSING;
        assert_eq!(
            close_with(&world, &mut session, &ext),
            Z_ERR_SESSION_CLOSED,
            "the step on the closed session's subscriber"
        );
        assert!(!z_internal_subscriber_check(&gone), "its handle let go");
        assert!(
            z_internal_subscriber_check(&kept),
            "the step before it not made"
        );
        assert_eq!(kept_drops.load(Ordering::SeqCst), 0, "its closure held");
        assert!(
            !z_session_is_closed(z_session_loan(&*session)),
            "the session not closed"
        );
        assert_eq!(state_of(&session), (Z_OK, ZEXT_SESSION_CLOSING, false));
        let mut late_closure = counted_closure(&late_drops);
        let mut late: z_owned_subscriber_t = std::mem::zeroed();
        assert_ne!(
            z_declare_subscriber(
                z_session_loan(&*session),
                &mut late,
                key,
                z_closure_sample_move(&mut late_closure),
                std::ptr::null(),
            ),
            Z_OK,
            "a declaration on a closing session is refused"
        );
        assert!(!z_internal_subscriber_check(&late), "and writes no handle");
        assert_eq!(
            close_with(&world, &mut session, &ext),
            Z_OK,
            "the second call goes on"
        );
        assert!(!z_internal_subscriber_check(&kept));
        assert_eq!(kept_drops.load(Ordering::SeqCst), 1, "its closure, once");
        assert_eq!(state_of(&session).1, ZEXT_SESSION_CLOSED);
        World::release(session);
        World::release(other);
    }
}

/// What `zext_session_get_state` answers for `node`'s session: its code, phase and `busy`.
#[cfg(feature = "session-state")]
fn state_of(node: &Node) -> (i8, u8, bool) {
    use wz_capi_pico::session_state::{zext_session_get_state, zext_session_state_t};
    // SAFETY: a struct of plain fields, its size stated as a program states it.
    let mut out: zext_session_state_t = unsafe { std::mem::zeroed() };
    out.struct_size = std::mem::size_of::<zext_session_state_t>();
    // SAFETY: a session of the world's and a local struct.
    let code = unsafe { zext_session_get_state(z_session_loan(&**node), &mut out) };
    (code, out.phase, out.busy)
}

/// A session whose key set is closed, declared into through each of the program's ways.
#[cfg(all(feature = "key-set-closed", feature = "config-policy"))]
mod closed_key_set {
    use wz_capi_pico::config_policy::zext_config_set_policy;
    use wz_capi_pico::entity_kind::ZEXT_ENTITY_PUBLISHER;
    use wz_capi_pico::key_set::{zext_config_set_key_set, zext_key_set_entity_t, zext_key_set_t};
    use wz_capi_pico::result::{ZEXT_ERR_KEY_OUTSIDE_SET, ZEXT_ERR_KEY_ROLE_UNDECLARED};
    use wz_capi_pico::{z_declare_subscriber, z_subscriber_move, z_undeclare_subscriber};

    use super::*;

    // One key, "lab/ks/pub", and a publisher on it. A key's cells are publisher, subscriber,
    // queryable, querier, token.
    static TEXT: &[u8] = b"lab/ks/pub";
    static ENDS: [u32; 1] = [10];
    static OFFSETS: [u32; 6] = [0, 1, 1, 1, 1, 1];
    static MEMBERS: [u32; 1] = [0];
    static ENTITIES: [zext_key_set_entity_t; 1] = [zext_key_set_entity_t {
        kind: ZEXT_ENTITY_PUBLISHER,
        reserved: 0,
        link_set: 0,
        key: 0,
    }];

    /// How a program declares an entity into its session.
    #[derive(Clone, Copy, Debug)]
    enum Way {
        /// Through its door, the session open.
        Opened,
        /// Through its door, the session prepared and not started.
        Prepared,
        /// As an element of its open, behind the publisher the set declares.
        ByOpen,
    }

    /// A config of `streams` that listens, its key set closed over the one key.
    fn closed(streams: &Arc<Streams>) -> z_owned_config_t {
        let mut config = listening(streams, Streams::LOCATOR);
        let set = zext_key_set_t {
            struct_size: std::mem::size_of::<zext_key_set_t>(),
            text: TEXT.as_ptr().cast(),
            text_len: TEXT.len(),
            ends: ENDS.as_ptr(),
            key_count: ENDS.len(),
            offsets: OFFSETS.as_ptr(),
            offset_count: OFFSETS.len(),
            members: MEMBERS.as_ptr(),
            member_count: MEMBERS.len(),
            entities: ENTITIES.as_ptr(),
            entity_count: ENTITIES.len(),
        };
        // SAFETY: a live config, and a set whose arrays are static.
        unsafe {
            let loaned = wz_capi_pico::z_config_loan_mut(&mut config);
            assert_eq!(
                zext_config_set_policy(loaned, c"key-set".as_ptr(), c"closed".as_ptr()),
                Z_OK
            );
            assert_eq!(zext_config_set_key_set(loaned, &set), Z_OK);
        }
        config
    }

    /// What a declaration on `key` answers a session closed over the one key, made `way`: of a
    /// publisher where `publishes` and of a subscriber otherwise. An entity declared is undeclared
    /// before its session closes, and one refused leaves its handle null.
    fn answered(way: Way, key: &CStr, publishes: bool) -> i8 {
        let (world, streams) = (World::new(), Streams::new());
        let drops = AtomicUsize::new(0);
        let (first_key, viewed) = (view(c"lab/ks/pub"), view(key));
        let mut config = closed(&streams);
        // SAFETY: every pointer is to a live value of this frame, of the kind its element or its
        // door names, and the closure is moved once.
        let code = unsafe {
            let viewed = z_view_keyexpr_loan(&viewed);
            let mut closure = counted_closure(&drops);
            let mut first: z_owned_publisher_t = std::mem::zeroed();
            let mut publ: z_owned_publisher_t = std::mem::zeroed();
            let mut sub: z_owned_subscriber_t = std::mem::zeroed();
            let (code, node) = match way {
                Way::ByOpen => {
                    let mut elements = [
                        publisher(z_view_keyexpr_loan(&first_key), &mut first),
                        if publishes {
                            publisher(viewed, &mut publ)
                        } else {
                            subscriber(ZEXT_DECLARE_SUBSCRIBER, viewed, &mut closure, &mut sub)
                        },
                    ];
                    match open_with(&world, &mut config, elements.as_mut_ptr(), elements.len()) {
                        Ok(node) => (Z_OK, Some(node)),
                        Err(code) => {
                            assert!(!z_internal_publisher_check(&first), "undone");
                            (code, None)
                        }
                    }
                }
                Way::Opened | Way::Prepared => {
                    let node = if matches!(way, Way::Prepared) {
                        prepared_from(&world, &mut config)
                    } else {
                        open_with(&world, &mut config, std::ptr::null_mut(), 0)
                            .expect("a closed session opens")
                    };
                    let session = z_session_loan(&*node);
                    let code = if publishes {
                        z_declare_publisher(session, &mut publ, viewed, std::ptr::null())
                    } else {
                        let callback = z_closure_sample_move(&mut closure);
                        z_declare_subscriber(session, &mut sub, viewed, callback, std::ptr::null())
                    };
                    (code, Some(node))
                }
            };
            assert_eq!(z_internal_publisher_check(&publ), publishes && code == Z_OK);
            assert_eq!(
                z_internal_subscriber_check(&sub),
                !publishes && code == Z_OK
            );
            for publ in [&mut publ, &mut first] {
                if z_internal_publisher_check(publ) {
                    assert_eq!(z_undeclare_publisher(z_publisher_move(publ)), Z_OK);
                }
            }
            if z_internal_subscriber_check(&sub) {
                assert_eq!(z_undeclare_subscriber(z_subscriber_move(&mut sub)), Z_OK);
            }
            if let Some(node) = node {
                world.close(node);
            }
            if publishes {
                wz_capi_pico::z_closure_sample_drop(z_closure_sample_move(&mut closure));
            }
            code
        };
        assert_eq!(drops.load(Ordering::SeqCst), 1, "the closure, once");
        code
    }

    /// A declaration on a key outside the set answers `ZEXT_ERR_KEY_OUTSIDE_SET` and one in a role
    /// the set does not declare on its key `ZEXT_ERR_KEY_ROLE_UNDECLARED`, whichever way the program
    /// makes it, and an open refused for its element undoes the one before it. The CONTROL is the
    /// publisher the set declares. Turned red by a gate the session is given as its links are opened,
    /// which a declaration made before passes.
    #[test]
    fn each_way_to_declare_asks_the_key_set() {
        let _program = crate::programs::admit();
        for way in [Way::Opened, Way::Prepared, Way::ByOpen] {
            assert_eq!(answered(way, c"lab/ks/pub", true), Z_OK, "{way:?}: CONTROL");
            for publishes in [true, false] {
                assert_eq!(
                    answered(way, c"lab/ks/elsewhere", publishes),
                    ZEXT_ERR_KEY_OUTSIDE_SET,
                    "{way:?}, a publisher: {publishes}"
                );
            }
            assert_eq!(
                answered(way, c"lab/ks/pub", false),
                ZEXT_ERR_KEY_ROLE_UNDECLARED,
                "{way:?}"
            );
        }
    }
}

// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
//! The reply doors as a program meets them: a queryable of one session of the simulated world
//! answers the gets of another, and what each door answers is read beside what the asking session
//! hears of it. Nothing of the engine is replaced: the doors reach the listener's own engine by the
//! row of the call its dispatch handed the callback, and the replies cross the world's link.

use super::*;
use core::cell::{Cell, RefCell};
use core::ptr::NonNull;
use core::sync::atomic::Ordering;
use std::ffi::{CStr, CString};
use std::sync::Arc;

use crate::result::Z_ERR_NULL;
use crate::sim_world::{Node, World};
use crate::{
    z_closure_reply, z_closure_reply_move, z_get, z_get_options_default, z_get_options_t,
    z_loaned_reply_t, z_owned_closure_reply_t, z_reply_is_ok, z_reply_ok, z_sample_attachment,
    z_sample_express, z_sample_keyexpr, z_sample_kind, z_session_loan, z_view_keyexpr_from_str,
    z_view_keyexpr_loan, z_view_keyexpr_t, Z_SAMPLE_KIND_DELETE,
};

/// What a door does with a query its queryable is handed, inside the callback.
type Door = dyn FnMut(*const z_loaned_query_t);

/// `door` as the queryable's state holds it for one get, its lifetime erased.
///
/// # Safety
/// The pointer is not read once the borrow of `door` ends.
unsafe fn lend<'a>(door: &'a mut (dyn FnMut(*const z_loaned_query_t) + 'a)) -> NonNull<Door> {
    let lent = NonNull::from(door);
    // SAFETY: only the lifetime is erased; the caller takes the pointer back inside the borrow.
    unsafe {
        core::mem::transmute::<NonNull<dyn FnMut(*const z_loaned_query_t) + 'a>, NonNull<Door>>(
            lent,
        )
    }
}

/// What the asking session heard of one reply: its form, the key a sample came under, its
/// attachment when it carried one, its express bit and the replier it names.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Heard {
    form: &'static str,
    key: String,
    attachment: Option<Vec<u8>>,
    express: bool,
    #[cfg(feature = "unstable-api")]
    replier: Option<([u8; 16], u32)>,
}

impl Heard {
    /// What `reply` carries.
    ///
    /// # Safety
    /// `reply` is the reply a get's callback was handed.
    unsafe fn of(reply: *const z_loaned_reply_t) -> Self {
        #[cfg(feature = "unstable-api")]
        let replier = {
            let mut id = crate::entity::z_entity_global_id_t {
                zid: crate::zid::z_id_t { id: [0; 16] },
                eid: 0,
            };
            // SAFETY: the caller's reply, and an out of this frame.
            unsafe { crate::get::z_reply_replier_id(reply, &mut id) }.then_some((id.zid.id, id.eid))
        };
        // SAFETY: the caller's reply.
        if !unsafe { z_reply_is_ok(reply) } {
            return Self {
                form: "err",
                key: String::new(),
                attachment: None,
                express: false,
                #[cfg(feature = "unstable-api")]
                replier,
            };
        }
        // SAFETY: a data reply lends its sample for the callback.
        unsafe {
            let sample = z_reply_ok(reply);
            let attachment = crate::bytes::bytes_ref(z_sample_attachment(sample))
                .map(|bytes| bytes.as_slice().to_vec())
                .filter(|bytes| !bytes.is_empty());
            Self {
                form: if z_sample_kind(sample) == Z_SAMPLE_KIND_DELETE {
                    "del"
                } else {
                    "put"
                },
                key: keyexpr_str(z_sample_keyexpr(sample))
                    .unwrap_or_default()
                    .to_owned(),
                attachment,
                express: z_sample_express(sample),
                #[cfg(feature = "unstable-api")]
                replier,
            }
        }
    }
}

/// The state the queryable's callback and the get's callbacks share with the test, all of them
/// run on the test's thread, which steps the world's sessions.
#[derive(Default)]
struct State {
    /// The door of the get being asked, lent for the get ([`Answering::ask`]).
    door: Cell<Option<NonNull<Door>>>,
    /// How many queries the queryable was handed.
    asked: Cell<usize>,
    /// What the get heard.
    heard: RefCell<Vec<Heard>>,
    /// Whether the get ended.
    ended: Cell<bool>,
}

/// The queryable's callback: the door lent for the get runs on the query.
unsafe extern "C" fn answer(query: *const z_loaned_query_t, context: *mut c_void) {
    // SAFETY: the context is the test's `State`, which outlives the queryable.
    let state = unsafe { &*context.cast::<State>() };
    state.asked.set(state.asked.get() + 1);
    if let Some(mut door) = state.door.get() {
        // SAFETY: the door is lent for the get whose turns run this callback (`lend`).
        unsafe { door.as_mut()(query) };
    }
}

/// A get's callback: what each reply carries is noted.
unsafe extern "C" fn heard(reply: *mut z_loaned_reply_t, context: *mut c_void) {
    // SAFETY: as `answer`'s; the reply is the callback's own.
    let state = unsafe { &*context.cast::<State>() };
    state.heard.borrow_mut().push(unsafe { Heard::of(reply) });
}

/// A get's drop: its end.
unsafe extern "C" fn ended(context: *mut c_void) {
    // SAFETY: as `answer`'s.
    let state = unsafe { &*context.cast::<State>() };
    state.ended.set(true);
}

/// A payload of `text`.
fn payload(text: &CStr) -> crate::abi::z_owned_bytes_t {
    let mut bytes = crate::abi::z_owned_bytes_t::null_value();
    // SAFETY: a local payload and a C string.
    assert_eq!(
        unsafe { crate::bytes::z_bytes_copy_from_str(&mut bytes, text.as_ptr()) },
        Z_OK
    );
    bytes
}

/// A keyexpr view of `text`, checked.
fn view_key(text: &CStr) -> crate::abi::z_view_keyexpr_t {
    // SAFETY: a zeroed view is the null one, which the constructor overwrites.
    let mut key: crate::abi::z_view_keyexpr_t = unsafe { core::mem::zeroed() };
    // SAFETY: a local view and a C string.
    assert_eq!(
        unsafe { crate::keyexpr::z_view_keyexpr_from_str(&mut key, text.as_ptr()) },
        Z_OK
    );
    key
}

/// A Put reply of one byte to `query` under `key`, with no options.
///
/// # Safety
/// `query` is the query a callback was handed or a kept one, `key` null or a live loaned keyexpr.
unsafe fn put_reply(query: *const z_loaned_query_t, key: *const z_loaned_keyexpr_t) -> ZResult {
    let mut payload = payload(c"p");
    // SAFETY: the caller's.
    unsafe {
        z_query_reply(
            query,
            key,
            crate::bytes::z_bytes_move(&mut payload),
            core::ptr::null(),
        )
    }
}

/// A listener of the world declaring a queryable of one key, and a dialler that asks it.
struct Answering {
    world: Arc<World>,
    listener: Node,
    dialler: Node,
    queryable: z_owned_queryable_t,
    key: z_view_keyexpr_t,
    /// Shared, not boxed: moving a box into `Self` would end the pointer the queryable's
    /// closure was handed of it.
    state: std::rc::Rc<State>,
    /// Whether the listener and its queryable stand ([`Self::close_listener`]).
    listening: bool,
}

impl Answering {
    /// The two sessions, the listener's queryable of `key` declared and known to the dialler.
    fn open(key: &'static CStr) -> Self {
        let state = std::rc::Rc::<State>::default();
        let context = std::rc::Rc::as_ptr(&state).cast_mut().cast::<c_void>();
        let world = World::new();
        let listener = world.listening();
        // SAFETY: every pointer is to a live owned value of this frame, and the state outlives the
        // queryable, undeclared before it goes (`Self::end`).
        unsafe {
            let mut view: z_view_keyexpr_t = core::mem::zeroed();
            assert_eq!(z_view_keyexpr_from_str(&mut view, key.as_ptr()), Z_OK);
            let mut closure: z_owned_closure_query_t = core::mem::zeroed();
            assert_eq!(
                z_closure_query(&mut closure, Some(answer), None, context),
                Z_OK
            );
            let mut options: z_queryable_options_t = core::mem::zeroed();
            z_queryable_options_default(&mut options);
            let mut queryable: z_owned_queryable_t = core::mem::zeroed();
            assert_eq!(
                z_declare_queryable(
                    z_session_loan(&*listener),
                    &mut queryable,
                    z_view_keyexpr_loan(&view),
                    z_closure_query_move(&mut closure),
                    &options,
                ),
                Z_OK
            );
            // The world rests after the dialler's open: the queryable's declaration has reached
            // the dialler, so its first get reaches the queryable.
            let dialler = world.dialling();
            world.turns_to_rest();
            Self {
                world,
                listener,
                dialler,
                queryable,
                key: view,
                state,
                listening: true,
            }
        }
    }

    /// The listener's zid.
    fn listener_zid(&self) -> [u8; 16] {
        // SAFETY: the listener is open.
        unsafe { crate::zid::z_info_zid(z_session_loan(&*self.listener)) }.id
    }

    /// Send one get of the dialler under `parameters`, its replies handed as they come, with no
    /// deadline inside the test's waits: only its Final ends it.
    fn send_get(&self, parameters: &CStr) {
        self.state.heard.borrow_mut().clear();
        self.state.ended.set(false);
        self.state.asked.set(0);
        let context = std::rc::Rc::as_ptr(&self.state).cast_mut().cast::<c_void>();
        // SAFETY: the closure's context is the state, which outlives the dialler's gets.
        unsafe {
            let mut reply: z_owned_closure_reply_t = core::mem::zeroed();
            assert_eq!(
                z_closure_reply(&mut reply, Some(heard), Some(ended), context),
                Z_OK
            );
            let mut get: z_get_options_t = core::mem::zeroed();
            z_get_options_default(&mut get);
            get.consolidation = crate::get::z_query_consolidation_none();
            get.timeout_ms = 120_000;
            assert_eq!(
                z_get(
                    z_session_loan(&*self.dialler),
                    z_view_keyexpr_loan(&self.key),
                    parameters.as_ptr(),
                    z_closure_reply_move(&mut reply),
                    &mut get,
                ),
                Z_OK
            );
        }
    }

    /// Ask once under `parameters`, `door` run on the query inside its callback: what the get
    /// heard by its end.
    fn ask(&self, parameters: &CStr, door: &mut dyn FnMut(*const z_loaned_query_t)) -> Vec<Heard> {
        // SAFETY: taken back below, before `door`'s borrow ends.
        self.state.door.set(Some(unsafe { lend(door) }));
        self.send_get(parameters);
        self.world
            .turns_until("the get to end", || self.state.ended.get());
        self.state.door.set(None);
        assert_eq!(self.state.asked.get(), 1, "the queryable was asked once");
        self.state.heard.take()
    }

    /// Ask once under `parameters`, `door` run on the query inside its callback, and return as
    /// the callback did, the get left standing.
    fn ask_open(&self, parameters: &CStr, door: &mut dyn FnMut(*const z_loaned_query_t)) {
        // SAFETY: as `Self::ask`'s.
        self.state.door.set(Some(unsafe { lend(door) }));
        self.send_get(parameters);
        self.world
            .turns_until("the query to reach the queryable", || {
                self.state.asked.get() > 0
            });
        self.state.door.set(None);
    }

    /// The listener's queryable undeclared and its session closed, while the dialler stands.
    fn close_listener(&mut self) {
        // SAFETY: the queryable is the one declared at the open, undeclared once.
        assert_eq!(
            unsafe { z_undeclare_queryable(z_queryable_move(&mut self.queryable)) },
            Z_OK
        );
        assert_eq!(self.world.close(&mut self.listener), Z_OK);
        self.listening = false;
    }

    /// Both sessions closed, the queryable undeclared first where it stands.
    fn end(mut self) {
        if self.listening {
            self.close_listener();
        }
        let Self {
            world,
            listener,
            mut dialler,
            ..
        } = self;
        assert_eq!(world.close(&mut dialler), Z_OK);
        world.end([listener, dialler]);
    }
}

/// zenoh-pico's reading of a bare `_anyke` as its source spells it
/// (`vendor/zenoh-pico/src/utils/query_params.c` @ `bool _z_parameters_has_anyke(`): every
/// occurrence of the token whose left is the list's start or a `;` and whose right is its end
/// or a `;`, the search going on past the token and one byte more. The oracle the door's
/// answers are held to.
fn pico_has_anyke(parameters: &[u8]) -> bool {
    const TOKEN: &[u8] = b"_anyke";
    let mut start = 0usize;
    while let Some(found) = parameters[start..]
        .windows(TOKEN.len())
        .position(|window| window == TOKEN)
    {
        let at = start + found;
        let left = at == 0 || parameters[at - 1] == b';';
        let right = at + TOKEN.len() == parameters.len() || parameters[at + TOKEN.len()] == b';';
        if left && right {
            return true;
        }
        start = at + TOKEN.len() + 1;
        if start > parameters.len() {
            break;
        }
    }
    false
}

/// The door judges no reply key: the listener's engine, reading the query's parameters in
/// zenoh-pico's dialect, does, and the door answers its verdict. Over every list of one to three
/// segments drawn from the shapes on which zenoh-pico's byte scan and zenoh's key split part (a
/// valued flag, a prefix, a suffix, an `&` list, an empty segment), with and without a trailing
/// `;`, and a list that is not UTF-8: a reply under the query's key is sent, one off it is sent
/// where zenoh-pico finds a bare `_anyke` and answered `Z_ERR_KEYEXPR_NOT_MATCH`, sending
/// nothing, where it does not, and `z_query_accepts_replies` answers the same reading; the
/// asking session hears what was sent. Turned red by the engine reading zenoh's dialect
/// (`\xff;_anyke`, `_anyke=true`), or by `reply_code` answering `Z_OK` for a refusal.
#[test]
#[cfg_attr(
    miri,
    ignore = "the test asks 2,222 gets through two sessions, which the interpreter has not ended in 35 minutes"
)]
fn the_door_answers_the_responders_verdict_as_pico_does() {
    use crate::reply_keyexpr::{Z_REPLY_KEYEXPR_ANY, Z_REPLY_KEYEXPR_MATCHING_QUERY};
    let segments: [&[u8]; 10] = [
        b"_anyke",
        b"_anyke=",
        b"_anyke=true",
        b"x_anyke",
        b"_anykex",
        b"a=1",
        b"",
        b"_anyke&b=2",
        b"b=2&_anyke",
        b"_max=5",
    ];
    let mut lists: Vec<Vec<u8>> = Vec::new();
    for a in segments {
        lists.push(a.to_vec());
        for b in segments {
            lists.push([a, b].join(&b';'));
            for c in segments {
                lists.push([a, b, c].join(&b';'));
            }
        }
    }
    let trailing: Vec<Vec<u8>> = lists
        .iter()
        .map(|l| [l.as_slice(), b";".as_slice()].concat())
        .collect();
    lists.extend(trailing);
    lists.push(b"\xff;_anyke".to_vec());
    lists.push(b"\xff;_anyke=1".to_vec());

    let answering = Answering::open(c"a/b");
    let (own, other) = (view_key(c"a/b"), view_key(c"z/k"));
    let mut flagged = 0usize;
    for list in &lists {
        let shown = String::from_utf8_lossy(list);
        let anyke = pico_has_anyke(list);
        flagged += usize::from(anyke);
        let parameters = CString::new(list.clone()).expect("no NUL in a list");
        let mut answered = None;
        let heard = answering.ask(&parameters, &mut |query| {
            // SAFETY: the query the callback was handed, and keys of this frame.
            answered = Some(unsafe {
                (
                    z_query_accepts_replies(query),
                    z_query_reply_del(query, z_view_keyexpr_loan(&own), core::ptr::null()),
                    z_query_reply_del(query, z_view_keyexpr_loan(&other), core::ptr::null()),
                )
            });
        });
        let (accepts, own_code, other_code) = answered.expect("the door ran");
        assert_eq!(
            accepts,
            if anyke {
                Z_REPLY_KEYEXPR_ANY
            } else {
                Z_REPLY_KEYEXPR_MATCHING_QUERY
            },
            "{shown:?}"
        );
        assert_eq!(own_code, Z_OK, "{shown:?}");
        assert_eq!(
            other_code,
            if anyke { Z_OK } else { Z_ERR_KEYEXPR_NOT_MATCH },
            "{shown:?}"
        );
        assert_eq!(heard.len(), 1 + usize::from(anyke), "{shown:?}");
    }
    answering.end();
    assert!(
        flagged > 0 && flagged < lists.len(),
        "the corpus holds both answers: {flagged} of {}",
        lists.len()
    );
    assert!(pico_has_anyke(b"\xff;_anyke") && !pico_has_anyke(b"_anyke=true"));
}

/// A reply goes out under the key it is handed: the loan `z_query_keyexpr` hands out, a key the
/// program made, and one not in canon form that an unchecked view holds, whose form is judged
/// where a key is made and not where it is sent. Whether the query covers it is judged all the
/// same. Turned red by a reply door that judges the form of its key.
#[test]
fn a_reply_is_sent_under_the_key_it_is_handed() {
    let answering = Answering::open(c"demo/**");
    let made = view_key(c"demo/q");
    // SAFETY: a zeroed view is a null one, which the unchecked constructor overwrites.
    let mut given: z_view_keyexpr_t = unsafe { core::mem::zeroed() };
    // SAFETY: a live view and a C string.
    unsafe { crate::keyexpr::z_view_keyexpr_from_str_unchecked(&mut given, c"demo/**/*".as_ptr()) };
    let mut codes = Vec::new();
    let heard = answering.ask(c"", &mut |query| {
        // SAFETY: the query the callback was handed; the keys are this frame's.
        unsafe {
            codes.push(put_reply(query, z_query_keyexpr(query)));
            codes.push(put_reply(query, z_view_keyexpr_loan(&made)));
            codes.push(put_reply(query, z_view_keyexpr_loan(&given)));
            codes.push(z_query_reply_del(
                query,
                z_view_keyexpr_loan(&given),
                core::ptr::null(),
            ));
        }
    });
    answering.end();
    assert_eq!(codes, [Z_OK; 4]);
    assert_eq!(
        heard
            .iter()
            .map(|heard| (heard.form, heard.key.as_str()))
            .collect::<Vec<_>>(),
        [
            ("put", "demo/**"),
            ("put", "demo/q"),
            ("put", "demo/**/*"),
            ("del", "demo/**/*")
        ]
    );
}

/// The three reply doors answer through one body: a Put and a Del under a key the query covers
/// are sent as their kinds, a Del the engine refuses for its key is answered
/// `Z_ERR_KEYEXPR_NOT_MATCH` and a null key `Z_ERR_NULL`, an Err names no key and is sent, and
/// a null query is `Z_ERR_NULL` with its moved payload consumed. Every reply names the listener's
/// session, with entity id 0, as zenoh-pico names itself on every reply
/// (`vendor/zenoh-pico/src/net/primitives.c` @ `_z_n_msg_make_reply_ok_put(&z_msg, &zn->_local_zid,`).
/// Turned red by a body that judges an Err's key (the Err with a null key refused), one that
/// answers `Z_OK` for a reply the engine refused, a Del sent as a Put, or a reply naming another
/// responder.
#[test]
fn each_reply_door_answers_through_one_body() {
    let answering = Answering::open(c"demo/q");
    let (own, other) = (view_key(c"demo/q"), view_key(c"other/k"));
    let mut codes = Vec::new();
    let mut consumed = true;
    let heard = answering.ask(c"", &mut |query| {
        // SAFETY: the query the callback was handed, and values of this frame.
        unsafe {
            let (own, other) = (z_view_keyexpr_loan(&own), z_view_keyexpr_loan(&other));
            codes.push(put_reply(query, own));
            codes.push(z_query_reply_del(query, own, core::ptr::null()));
            codes.push(z_query_reply_del(query, other, core::ptr::null()));
            codes.push(z_query_reply_del(
                query,
                core::ptr::null(),
                core::ptr::null(),
            ));
            let mut value = payload(c"e");
            codes.push(z_query_reply_err(
                query,
                crate::bytes::z_bytes_move(&mut value),
                core::ptr::null(),
            ));
            let mut lost = payload(c"lost");
            codes.push(z_query_reply_err(
                core::ptr::null(),
                crate::bytes::z_bytes_move(&mut lost),
                core::ptr::null(),
            ));
            consumed = !crate::bytes::z_internal_bytes_check(&lost);
        }
    });
    let zid = answering.listener_zid();
    answering.end();
    assert_eq!(
        codes,
        [
            Z_OK,
            Z_OK,
            Z_ERR_KEYEXPR_NOT_MATCH,
            Z_ERR_NULL,
            Z_OK,
            Z_ERR_NULL,
        ]
    );
    assert!(consumed, "the refused reply's payload is consumed");
    assert_eq!(
        heard
            .iter()
            .map(|heard| (heard.form, heard.key.as_str()))
            .collect::<Vec<_>>(),
        [("put", "demo/q"), ("del", "demo/q"), ("err", "")]
    );
    #[cfg(feature = "unstable-api")]
    assert!(
        heard.iter().all(|heard| heard.replier == Some((zid, 0))),
        "every reply names the listener with entity id 0: {heard:?}"
    );
    #[cfg(not(feature = "unstable-api"))]
    let _ = zid;
}

/// What a reply door was moved is consumed whatever it answers: refused for a null query, a null
/// key or a key outside the query, in canon form or not, a Put has spent its payload, its
/// attachment and its encoding, a Del its attachment and an Err its encoding, each a value that
/// frees once; an encoding is left its id, as zenoh-pico's calls leave it. The CONTROL is each door's reply answered, which spends the same and is heard, a
/// Put and an Err of no payload among them. Turned red by a refusal read before what the door was moved is taken (`send_reply`), as
/// a split of the two may leave it.
#[test]
fn a_refused_reply_consumes_everything_it_was_moved() {
    use crate::encoding::{spent, z_owned_encoding_t};
    let encoding = || {
        let mut owned = z_owned_encoding_t::null_value();
        // SAFETY: `owned` is a live, writable struct and the text NUL-terminated.
        assert_eq!(
            unsafe { crate::encoding::z_encoding_from_str(&mut owned, c"text/plain;s".as_ptr()) },
            Z_OK
        );
        owned
    };
    let answering = Answering::open(c"demo/q");
    // SAFETY: zeroed views are null ones, which the unchecked constructor overwrites.
    let mut keys: [crate::abi::z_view_keyexpr_t; 3] = unsafe { core::mem::zeroed() };
    for (key, text) in keys.iter_mut().zip([c"demo/q", c"demo//q", c"other/k"]) {
        // SAFETY: a live view and a C string.
        unsafe { crate::keyexpr::z_view_keyexpr_from_str_unchecked(key, text.as_ptr()) };
    }
    // Each door's call: what it answered and what it should, and whether each value it was moved
    // was spent.
    let mut wrong: Vec<String> = Vec::new();
    let heard = answering.ask(c"", &mut |query| {
        // SAFETY: the query the callback was handed, and values of this frame.
        unsafe {
            let [own, crooked, other] = &keys;
            let [own, crooked, other] =
                [own, crooked, other].map(|key| crate::keyexpr::z_view_keyexpr_loan(key));
            let null = core::ptr::null();
            // A query, a key, whether a payload is moved, and what the door answers.
            for (query, key, paid, want) in [
                (query, own, true, Z_OK),
                (null, own, true, Z_ERR_NULL),
                (query, core::ptr::null(), true, Z_ERR_NULL),
                (query, crooked, true, Z_ERR_KEYEXPR_NOT_MATCH),
                (query, own, false, Z_OK),
            ] {
                let (mut value, mut attachment, mut coding) =
                    (payload(c"p"), payload(c"a"), encoding());
                let mut put: z_query_reply_options_t = core::mem::zeroed();
                z_query_reply_options_default(&mut put);
                put.attachment = crate::bytes::z_bytes_move(&mut attachment);
                put.encoding = crate::encoding::z_encoding_move(&mut coding);
                let moved = if paid {
                    crate::bytes::z_bytes_move(&mut value)
                } else {
                    core::ptr::null_mut()
                };
                let code = z_query_reply(query, key, moved, &put);
                if code != want
                    || crate::bytes::z_internal_bytes_check(&value) == paid
                    || crate::bytes::z_internal_bytes_check(&attachment)
                    || !spent(&coding)
                {
                    wrong.push(format!("put answered {code}, wanted {want}"));
                }
                crate::bytes::z_bytes_drop(crate::bytes::z_bytes_move(&mut value));
            }
            for (query, key, want) in [
                (query, own, Z_OK),
                (null, own, Z_ERR_NULL),
                (query, core::ptr::null(), Z_ERR_NULL),
                (query, crooked, Z_ERR_KEYEXPR_NOT_MATCH),
                (query, other, Z_ERR_KEYEXPR_NOT_MATCH),
            ] {
                let mut attachment = payload(c"a");
                let mut del: z_query_reply_del_options_t = core::mem::zeroed();
                z_query_reply_del_options_default(&mut del);
                del.attachment = crate::bytes::z_bytes_move(&mut attachment);
                let code = z_query_reply_del(query, key, &del);
                if code != want || crate::bytes::z_internal_bytes_check(&attachment) {
                    wrong.push(format!("del answered {code}, wanted {want}"));
                }
            }
            for (query, paid, want) in [
                (query, true, Z_OK),
                (null, true, Z_ERR_NULL),
                (query, false, Z_OK),
            ] {
                let (mut value, mut coding) = (payload(c"e"), encoding());
                let mut err: z_query_reply_err_options_t = core::mem::zeroed();
                z_query_reply_err_options_default(&mut err);
                err.encoding = crate::encoding::z_encoding_move(&mut coding).cast();
                let moved = if paid {
                    crate::bytes::z_bytes_move(&mut value)
                } else {
                    core::ptr::null_mut()
                };
                let code = z_query_reply_err(query, moved, &err);
                if code != want
                    || crate::bytes::z_internal_bytes_check(&value) == paid
                    || !spent(&coding)
                {
                    wrong.push(format!("err answered {code}, wanted {want}"));
                }
                crate::bytes::z_bytes_drop(crate::bytes::z_bytes_move(&mut value));
            }
        }
    });
    answering.end();
    assert!(wrong.is_empty(), "{wrong:?}");
    assert_eq!(heard.len(), 5, "the five replies answered");
}

/// Each reply door reads its options through its own row: the attachment moved into a Put's and the
/// one moved into a Del's are heard each with its own reply. zenoh-pico alone sends the Del without
/// it (the cell `z_query_reply_del 0 scene-attachment`). Turned red by either's options read at
/// another offset than its own, a Del that lets its attachment go unsent, or a door that leaves the
/// caller holding what it moved.
#[test]
fn a_puts_attachment_and_a_dels_each_ride_their_reply() {
    let answering = Answering::open(c"demo/q");
    let mut answered = Vec::new();
    let heard = answering.ask(c"", &mut |query| {
        // SAFETY: the query the callback was handed, and values of this frame.
        unsafe {
            let own = z_query_keyexpr(query);
            let (mut value, mut attachment) = (payload(c"p"), payload(c"att"));
            let mut put: z_query_reply_options_t = core::mem::zeroed();
            z_query_reply_options_default(&mut put);
            put.attachment = crate::bytes::z_bytes_move(&mut attachment);
            answered.push((
                z_query_reply(query, own, crate::bytes::z_bytes_move(&mut value), &put),
                crate::bytes::z_internal_bytes_check(&attachment),
            ));
            let mut attachment = payload(c"del-att");
            let mut del: z_query_reply_del_options_t = core::mem::zeroed();
            z_query_reply_del_options_default(&mut del);
            del.attachment = crate::bytes::z_bytes_move(&mut attachment);
            answered.push((
                z_query_reply_del(query, own, &del),
                crate::bytes::z_internal_bytes_check(&attachment),
            ));
        }
    });
    answering.end();
    assert_eq!(
        answered,
        [(Z_OK, false), (Z_OK, false)],
        "each reply answered, and the attachment each was moved consumed"
    );
    assert_eq!(
        heard
            .iter()
            .map(|heard| (heard.form, heard.attachment.clone()))
            .collect::<Vec<_>>(),
        [
            ("put", Some(b"att".to_vec())),
            ("del", Some(b"del-att".to_vec()))
        ]
    );
}

/// A reply its link has no room for is not heard, and each of the three reply doors answers it as
/// zenoh-pico answers the send that failed (`vendor/zenoh-pico/src/net/primitives.c` @
/// `if (_z_send_n_msg(zn, &z_msg, Z_RELIABILITY_RELIABLE, Z_CONGESTION_CONTROL_BLOCK, NULL) != _Z_RES_OK) {`),
/// having consumed every value moved into it as one that went does: the payload, the attachment
/// and the encoding. The replies are made to a kept query outside its callback, on the link of a
/// program that takes nothing. The CONTROL is each reply before the first refused, answered `Z_OK`
/// and heard by the get once the program takes bytes again, no refused one among them. Behind them
/// the get hears one error, however many were refused, which says that the answer was cut. Turned
/// red by a cut answer that ends as a whole one, by a reply that went to nobody answered `Z_OK`
/// (`reply_code`, or an engine that tells it of none), or by a refused door that leaves the caller
/// holding what it moved.
///
/// Not where each face sends under a place of its own: the reply then waits in its call for room, on
/// the world's time, which only the calling thread would move (`StillClock::read_ns`).
#[cfg(not(feature = "face-send-places"))]
#[test]
fn a_reply_its_link_has_no_room_for_answers_the_failed_send_at_every_door() {
    /// More bytes of replies than a link of the build holds unsent.
    const REPLIES_AT_MOST: usize = 4_096;
    static LARGE: [u8; 4_000] = [0x5a; 4_000];
    let answering = Answering::open(c"demo/full");
    // SAFETY: an owned element's null value is all zero bits.
    let mut kept: z_owned_query_t = unsafe { core::mem::zeroed() };
    let mut code = crate::result::Z_ERR_GENERIC;
    // SAFETY: the query the callback was handed, and a null owned query of this frame.
    answering.ask_open(c"", &mut |query| code = unsafe { keep(query, &mut kept) });
    assert_eq!(code, Z_OK, "CONTROL: the query is kept");
    answering.world.turns_to_rest();
    // SAFETY: the kept query, live until it is dropped below, and values of this frame.
    unsafe {
        let query = z_query_loan(&kept);
        let own = z_query_keyexpr(query);
        let large = || {
            let mut value = crate::abi::z_owned_bytes_t::null_value();
            assert_eq!(
                crate::platform::z_bytes_from_static_buf(&mut value, LARGE.as_ptr(), LARGE.len()),
                Z_OK
            );
            value
        };
        let holds =
            |bytes: &crate::abi::z_owned_bytes_t| crate::bytes::z_internal_bytes_check(bytes);
        let put = || {
            let (mut value, mut attachment) = (large(), payload(c"att"));
            let mut options: z_query_reply_options_t = core::mem::zeroed();
            z_query_reply_options_default(&mut options);
            options.attachment = crate::bytes::z_bytes_move(&mut attachment);
            let moved = crate::bytes::z_bytes_move(&mut value);
            let code = z_query_reply(query, own, moved, &options);
            (code, holds(&value) || holds(&attachment))
        };
        assert_eq!(
            put(),
            (Z_OK, false),
            "CONTROL: a reply its link has room for"
        );
        answering.world.turns_to_rest();
        // A form whose sends wait in place holds no reply its link did not take, and another as
        // many as its link keeps.
        answering.world.cap_sends(0);
        let mut taken = 1;
        let refused = loop {
            let (code, still) = put();
            assert!(
                !still,
                "reply {taken} answered {code} consumed what it was moved"
            );
            if code != Z_OK || taken == REPLIES_AT_MOST {
                break code;
            }
            taken += 1;
        };
        assert_eq!(refused, Z_ERR_TRANSPORT_TX_FAILED, "after {taken} replies");

        // A del's frame is small enough to lie in what room the replies left, so it is told by one
        // whose attachment is as long as they are.
        let mut attachment = large();
        let mut options: z_query_reply_del_options_t = core::mem::zeroed();
        z_query_reply_del_options_default(&mut options);
        options.attachment = crate::bytes::z_bytes_move(&mut attachment);
        assert_eq!(
            (z_query_reply_del(query, own, &options), holds(&attachment)),
            (Z_ERR_TRANSPORT_TX_FAILED, false),
            "a del"
        );

        let mut value = large();
        let mut coding = crate::encoding::z_owned_encoding_t::null_value();
        assert_eq!(
            crate::encoding::z_encoding_from_str(&mut coding, c"text/plain;s".as_ptr()),
            Z_OK
        );
        let mut options: z_query_reply_err_options_t = core::mem::zeroed();
        z_query_reply_err_options_default(&mut options);
        options.encoding = crate::encoding::z_encoding_move(&mut coding).cast();
        let moved = crate::bytes::z_bytes_move(&mut value);
        assert_eq!(
            (
                z_query_reply_err(query, moved, &options),
                holds(&value),
                crate::encoding::spent(&coding)
            ),
            (Z_ERR_TRANSPORT_TX_FAILED, false, true),
            "an err"
        );

        answering.world.take_sends_whole();
        answering.world.turns_to_rest();
        z_query_drop(z_query_move(&mut kept));
        answering
            .world
            .turns_until("the get to end", || answering.state.ended.get());
        let heard = answering.state.heard.take();
        let mut forms = vec!["put"; taken];
        forms.push("err");
        assert_eq!(
            heard.iter().map(|heard| heard.form).collect::<Vec<_>>(),
            forms,
            "the replies answered sent, and behind them the error of a cut answer"
        );
    }
    answering.end();
}

/// Clone the query a callback is handed into `kept`: what `z_query_clone` answered.
///
/// # Safety
/// `query` is the query a callback was handed, and `kept` a null owned query.
unsafe fn keep(query: *const z_loaned_query_t, kept: &mut z_owned_query_t) -> ZResult {
    // SAFETY: the caller's.
    unsafe { z_query_clone(kept, query) }
}

/// A clone of a kept query is one count more of the same object, not a copy: it reads the same
/// key where the kept query lies, a drop of either lets go of nothing while the other holds it,
/// and the last one let go of releases the keep once, which is when the query's Final leaves and
/// the get ends. The clone outlives the query it was cloned from, reads its key and replies on its
/// route (its session closed answers as closed, as the first would). The CONTROL is the escape,
/// kept. Turned red by a clone that copies, one refused, a drop that releases the keep while a
/// clone holds it, or a keep released twice.
#[test]
fn a_cloned_querys_keep_is_released_once_after_its_last_clone() {
    let mut answering = Answering::open(c"demo/kept/clones");
    // SAFETY: an owned element's null value is all zero bits.
    let mut first: z_owned_query_t = unsafe { core::mem::zeroed() };
    let mut code = crate::result::Z_ERR_GENERIC;
    // SAFETY: the query the callback was handed, and a null owned query of this frame.
    answering.ask_open(c"", &mut |query| code = unsafe { keep(query, &mut first) });
    assert_eq!(code, Z_OK, "CONTROL: the query is kept");
    let released = || super::tests::KEEPS_RELEASED.with(Cell::get);
    let before = released();
    // SAFETY: an owned element's null value is all zero bits; the queries are live and owned
    // here, and each is dropped once.
    unsafe {
        let mut second: z_owned_query_t = core::mem::zeroed();
        assert_eq!(z_query_clone(&mut second, z_query_loan(&first)), Z_OK);
        let mut third: z_owned_query_t = core::mem::zeroed();
        assert_eq!(
            z_query_clone(&mut third, z_query_loan(&second)),
            Z_OK,
            "a clone of a clone is a clone"
        );
        assert!(
            first.handle == third.handle,
            "every clone is the one kept query"
        );
        z_query_drop(z_query_move(&mut first));
        z_query_drop(z_query_move(&mut second));
        assert_eq!(released(), before, "the third clone holds the keep");
        answering.world.turns_to_rest();
        assert!(
            !answering.state.ended.get(),
            "the get stands while the third clone holds the keep"
        );
        let query = z_query_loan(&third);
        assert_eq!(
            keyexpr_str(z_query_keyexpr(query)),
            Some("demo/kept/clones"),
            "the clone reads its key after the first was let go"
        );
        answering.close_listener();
        let mut value = payload(c"late");
        assert_eq!(
            z_query_reply(
                query,
                z_query_keyexpr(query),
                crate::bytes::z_bytes_move(&mut value),
                core::ptr::null()
            ),
            Z_ERR_SESSION_CLOSED,
            "the clone replies on the kept query's route"
        );
        z_query_drop(z_query_move(&mut third));
    }
    assert_eq!(
        released(),
        before + 1,
        "the last clone released the keep once"
    );
    answering.end();
}

/// A clone of a kept query whose count is at the most it holds is refused, answered
/// `Z_ERR_OVERFLOW` with the destination left null, and the count stays where it was rather than
/// wrap to nothing. The CONTROL is the clone one under the most, taken. Turned red by a count that
/// wraps, which would let the next drop release the keep under its clones.
#[test]
fn a_clone_past_the_most_a_count_holds_is_refused() {
    let answering = Answering::open(c"demo/kept/most");
    // SAFETY: an owned element's null value is all zero bits.
    let mut first: z_owned_query_t = unsafe { core::mem::zeroed() };
    let mut code = crate::result::Z_ERR_GENERIC;
    // SAFETY: as in the test above.
    answering.ask_open(c"", &mut |query| code = unsafe { keep(query, &mut first) });
    assert_eq!(code, Z_OK);
    // SAFETY: the kept query is live and owned here; its count is restored before its drop.
    unsafe {
        let marshal = &*first.handle.cast::<QueryMarshal>();
        let copies = &marshal.deferred().expect("a kept query").copies;
        copies.store(u32::MAX - 1, Ordering::SeqCst);
        let mut taken: z_owned_query_t = core::mem::zeroed();
        assert_eq!(
            z_query_clone(&mut taken, z_query_loan(&first)),
            Z_OK,
            "CONTROL"
        );
        let mut refused: z_owned_query_t = core::mem::zeroed();
        assert_eq!(
            z_query_clone(&mut refused, z_query_loan(&first)),
            crate::result::Z_ERR_OVERFLOW
        );
        assert!(!z_internal_query_check(&refused), "nothing was handed out");
        assert_eq!(copies.load(Ordering::SeqCst), u32::MAX);
        copies.store(2, Ordering::SeqCst);
        z_query_drop(z_query_move(&mut taken));
        z_query_drop(z_query_move(&mut first));
    }
    answering.end();
}

/// A query cloned inside its callback keeps its own key, holds its session weakly and asks it
/// whether the session is closed: its session closed refuses the copy's reply as a closed one.
/// The CONTROL is the clone, kept. Turned red by a copy that lends its key from the dispatch, or
/// asks the call it was cloned in, which said the session was open.
#[test]
fn a_kept_copy_asks_its_session_whether_it_closed() {
    let mut answering = Answering::open(c"demo/kept/closed");
    // SAFETY: an owned element's null value is all zero bits.
    let mut owned: z_owned_query_t = unsafe { core::mem::zeroed() };
    let mut code = crate::result::Z_ERR_GENERIC;
    // SAFETY: as in the tests above.
    answering.ask_open(c"", &mut |query| code = unsafe { keep(query, &mut owned) });
    assert_eq!(code, Z_OK, "CONTROL: the query is cloned");
    answering.close_listener();
    // SAFETY: the kept query is live, and the keys and payloads are this frame's.
    unsafe {
        let query = z_query_loan(&owned);
        assert_eq!(
            keyexpr_str(z_query_keyexpr(query)),
            Some("demo/kept/closed"),
            "the copy reads its own key"
        );
        let mut value = payload(c"late");
        assert_eq!(
            z_query_reply(
                query,
                z_query_keyexpr(query),
                crate::bytes::z_bytes_move(&mut value),
                core::ptr::null()
            ),
            Z_ERR_SESSION_CLOSED
        );
        z_query_drop(z_query_move(&mut owned));
    }
    answering.end();
}

/// A take of an owned query moves its cell whole, as zenoh-pico's `f_move` does: the destination
/// names the one kept query, its count of owners unchanged, and the owned query taken from is left
/// null, so a program that never drops it holds the keep no longer and one that drops it lets go of
/// nothing; the keep is released once, at the destination's drop. Turned red by a take of an owned
/// query's cell that counts one owner more (`query_holding`), or one that leaves the source
/// naming the query.
#[test]
fn a_take_of_an_owned_query_moves_it_and_leaves_it_null() {
    let answering = Answering::open(c"demo/kept/moved");
    // SAFETY: an owned element's null value is all zero bits.
    let mut first: z_owned_query_t = unsafe { core::mem::zeroed() };
    let mut code = crate::result::Z_ERR_GENERIC;
    // SAFETY: the query the callback was handed, and a null owned query of this frame.
    answering.ask_open(c"", &mut |query| code = unsafe { keep(query, &mut first) });
    assert_eq!(code, Z_OK, "CONTROL: the query is kept");
    let released = || super::tests::KEEPS_RELEASED.with(Cell::get);
    let before = released();
    // SAFETY: owned queries of this frame, each dropped once.
    unsafe {
        let kept = first.handle;
        let copies = &(*kept.cast::<QueryMarshal>())
            .deferred()
            .expect("a kept query")
            .copies;
        let owners = copies.load(Ordering::SeqCst);
        let mut second: z_owned_query_t = core::mem::zeroed();
        assert_eq!(
            z_query_take_from_loaned(&mut second, z_query_loan_mut(&mut first)),
            Z_OK
        );
        assert_eq!(second.handle, kept, "the one kept query, moved");
        assert!(!z_internal_query_check(&first), "the source is left null");
        assert_eq!(copies.load(Ordering::SeqCst), owners, "no owner more");
        z_query_drop(z_query_move(&mut first));
        assert_eq!(released(), before, "the emptied source let go of nothing");
        assert_eq!(
            keyexpr_str(z_query_keyexpr(z_query_loan(&second))),
            Some("demo/kept/moved")
        );
        z_query_drop(z_query_move(&mut second));
    }
    assert_eq!(released(), before + 1, "the keep is released once");
    answering.end();
}

/// A query a callback takes is kept, and the cell it was lent is left empty, as zenoh-pico's take
/// moves the value out of the loan: for the rest of the call the cell names no query, and the kept
/// query reads its key after the call. Turned red by a take that leaves the lent cell naming the
/// dispatch's marshal (`Holding::Lends` in `crate::abi::element_take_into`).
#[test]
fn a_query_taken_inside_its_callback_outlives_the_call() {
    let answering = Answering::open(c"demo/kept/taken");
    // SAFETY: an owned element's null value is all zero bits.
    let mut owned: z_owned_query_t = unsafe { core::mem::zeroed() };
    let mut code = crate::result::Z_ERR_GENERIC;
    let mut left_named = true;
    answering.ask_open(c"", &mut |query| {
        // SAFETY: the query's cell as the callback is handed it, made from a mutable place, and a
        // null owned query of this frame.
        unsafe {
            code = z_query_take_from_loaned(&mut owned, query.cast_mut());
            left_named = !z_query_keyexpr(query).is_null();
        }
    });
    assert_eq!(code, Z_OK);
    assert!(!left_named, "the lent cell is left empty");
    // SAFETY: the owned query the take wrote, dropped once.
    unsafe {
        assert_eq!(
            keyexpr_str(z_query_keyexpr(z_query_loan(&owned))),
            Some("demo/kept/taken")
        );
        z_query_drop(z_query_move(&mut owned));
    }
    answering.end();
}

/// A null owned query lends an empty cell, which names no query: a copy of it is refused, as there
/// is no query to hold once more, and a take of it is `Z_OK`, each with the destination left null.
/// Turned red by a reader that reads the empty cell's null handle as a marshal, or a copy that
/// answers as if a query were kept.
#[test]
fn a_null_query_lends_an_empty_one() {
    // SAFETY: owned queries of this frame, nulled before a door reads them.
    unsafe {
        let mut empty: z_owned_query_t = core::mem::zeroed();
        z_internal_query_null(&mut empty);
        let loaned = z_query_loan(&empty);
        assert!(!loaned.is_null(), "a null query lends its cell");
        assert!(z_query_keyexpr(loaned).is_null());
        let mut copy: z_owned_query_t = core::mem::zeroed();
        assert_eq!(z_query_clone(&mut copy, loaned), crate::result::Z_EINVAL);
        assert!(!z_internal_query_check(&copy));
        assert_eq!(
            z_query_clone(&mut copy, core::ptr::null()),
            crate::result::Z_ERR_NULL
        );
        assert_eq!(
            z_query_take_from_loaned(&mut copy, z_query_loan_mut(&mut empty)),
            Z_OK
        );
        assert!(!z_internal_query_check(&copy));
    }
}

/// What each reply costs the answering session, counted as its sends on the link, for n = 1, 8 and
/// 64 replies: each reply leaves in a send of its own as it is made, whether inside the callback
/// or to a query kept past it, and the Final in one more after them, at the dispatch's end or as
/// the last copy goes. Inside the callback the world turns nothing, so the asking session takes
/// in nothing until the callback returns, and its reception holds about fifty of these replies:
/// that count is asked as at most 32. The kept replies are each followed by a rest of the world,
/// as a program's would be by its read. The get hears every reply. Turned red by replies held
/// into one send, or by a kept reply that is sent only with the next.
#[test]
fn each_reply_leaves_in_a_send_of_its_own_kept_or_not() {
    /// The most replies asked inside one callback (above).
    const INSIDE_MOST: usize = 32;
    let mut counted = Vec::new();
    for n in [1_usize, 8, 64] {
        let answering = Answering::open(c"demo/turns");
        let sends = || answering.world.sends_of(&answering.listener);
        let inside = n.min(INSIDE_MOST);
        let before = sends();
        let mut codes = Vec::new();
        let heard = answering.ask(c"", &mut |query| {
            for _ in 0..inside {
                // SAFETY: the query the callback was handed and its own key.
                codes.push(unsafe { put_reply(query, z_query_keyexpr(query)) });
            }
        });
        let inside_sends = sends() - before;
        assert_eq!(codes, vec![Z_OK; inside], "each reply inside is taken");
        assert_eq!(heard.len(), inside, "the get hears each reply made inside");

        // SAFETY: an owned element's null value is all zero bits.
        let mut owned: z_owned_query_t = unsafe { core::mem::zeroed() };
        let mut code = crate::result::Z_ERR_GENERIC;
        // SAFETY: the query the callback was handed, and a null owned query of this frame.
        answering.ask_open(c"", &mut |query| code = unsafe { keep(query, &mut owned) });
        assert_eq!(code, Z_OK, "CONTROL: the query is kept");
        answering.world.turns_to_rest();
        let before = sends();
        // SAFETY: the kept query is live and owned here, and dropped once.
        unsafe {
            let query = z_query_loan(&owned);
            for _ in 0..n {
                assert_eq!(put_reply(query, z_query_keyexpr(query)), Z_OK);
                answering.world.turns_to_rest();
            }
            let kept = sends() - before;
            z_query_drop(z_query_move(&mut owned));
            answering
                .world
                .turns_until("the kept get to end", || answering.state.ended.get());
            let finals = sends() - before - kept;
            counted.push((n, inside_sends, kept, finals));
        }
        assert_eq!(
            answering.state.heard.borrow().len(),
            n,
            "the get hears each kept reply"
        );
        answering.end();
    }
    assert_eq!(
        counted,
        [(1, 2, 1, 1), (8, 9, 8, 1), (64, 33, 64, 1)],
        "(replies, sends of a callback's replies and its Final, sends of the kept replies, sends at \
         the last drop)"
    );
}

/// A refused escape gives back what it took: the query's place and its copies go back at the
/// refusal, so refusals past any pool's size leave the next escape its place and its room. Each
/// refused one is the escape of a copy of the asked query whose route names a session gone, which
/// refuses its keep as a closed one. The CONTROL is the escape of the asked query itself, granted
/// after them. Turned red by a refusal of `clone_query_marshal` that keeps the place or a copy.
#[test]
fn refused_escapes_leave_the_next_one_its_place() {
    let answering = Answering::open(c"demo/kept/again");
    let mut refused = Vec::new();
    let mut granted = crate::result::Z_ERR_GENERIC;
    answering.ask(c"", &mut |query| {
        // SAFETY: the query the callback was handed is the marshal its dispatch lent, read for the
        // call; the copy routed to no session is this frame's, bound where it lies.
        unsafe {
            let asked =
                crate::abi::handle_ref::<z_loaned_query_t, QueryMarshal>(query).expect("a query");
            let record = QueryRef {
                payload: Some(b"p"),
                attachment: Some(b"a"),
                ..QueryRef::new(
                    7,
                    asked.key_text(),
                    wz_session_core::sample::QosLevel::DEFAULT,
                )
            };
            let mut gone = QueryMarshal::new(&record);
            gone.answered = Answered::Call(Route {
                session: EngineHandle::vacant(),
                row: QueryRow {
                    generation: 1,
                    rid: 7,
                },
            });
            gone.bind();
            for _ in 0..256 {
                let mut owned: z_owned_query_t = core::mem::zeroed();
                refused.push(z_query_clone(
                    &mut owned,
                    crate::abi::Cell::lending(&gone).as_loaned(),
                ));
            }
            let mut owned: z_owned_query_t = core::mem::zeroed();
            granted = keep(query, &mut owned);
            if granted == Z_OK {
                z_query_drop(z_query_move(&mut owned));
            }
        }
    });
    answering.end();
    assert!(
        refused.iter().all(|&code| code == Z_ERR_SESSION_CLOSED),
        "{refused:?}"
    );
    assert_eq!(refused.len(), 256);
    assert_eq!(
        granted, Z_OK,
        "CONTROL: each refusal gave its place and its copies back"
    );
}

/// The gets of a key a program lends as made, with no check.
mod unchecked_get {
    use super::*;

    impl Answering {
        /// Send one get of the dialler on the key `text`, lent as a program lends a key it made
        /// with no check, with no parameters and no deadline inside the test's waits: what `z_get`
        /// answered.
        fn get_key(&self, text: &'static str) -> ZResult {
            self.state.heard.borrow_mut().clear();
            self.state.ended.set(false);
            self.state.asked.set(0);
            let context = core::ptr::from_ref(&*self.state)
                .cast_mut()
                .cast::<c_void>();
            let key = crate::abi::z_loaned_keyexpr_t::borrowed(text.as_ptr(), text.len());
            // SAFETY: the closure's context is the state, which outlives the dialler's gets; the
            // key and the options are of this frame.
            unsafe {
                let mut reply: z_owned_closure_reply_t = core::mem::zeroed();
                assert_eq!(
                    z_closure_reply(&mut reply, Some(heard), Some(ended), context),
                    Z_OK
                );
                let mut get: z_get_options_t = core::mem::zeroed();
                z_get_options_default(&mut get);
                get.timeout_ms = 120_000;
                z_get(
                    z_session_loan(&*self.dialler),
                    &key,
                    c"".as_ptr(),
                    z_closure_reply_move(&mut reply),
                    &mut get,
                )
            }
        }
    }

    /// `z_get` of a key not in canon form asks it as the key holds it, as zenoh-pico asks the text
    /// a key holds: a key's form is judged where the key is made, and an unchecked view is its
    /// maker's to answer for. The CONTROL is a key in canon form, asked as it is given. Turned red
    /// by `get_on_session` handing its engine a form for a key not in canon form.
    #[test]
    fn a_get_is_asked_under_its_key_as_the_key_holds_it() {
        let answering = Answering::open(c"demo/q/**");
        let asked = RefCell::new(Vec::<String>::new());
        let door: &mut dyn FnMut(*const z_loaned_query_t) = &mut |query| {
            // SAFETY: the query the callback was handed, whose key is lent for the callback.
            let key = unsafe { keyexpr_str(z_query_keyexpr(query)) }.unwrap_or_default();
            asked.borrow_mut().push(key.to_owned());
        };
        for (text, code) in [("demo/q/a", Z_OK), ("demo/q/**/*", Z_OK)] {
            // SAFETY: taken back below, before `door`'s borrow ends.
            answering.state.door.set(Some(unsafe { lend(&mut *door) }));
            assert_eq!(answering.get_key(text), code, "{text}");
            answering
                .world
                .turns_until("the get to end", || answering.state.ended.get());
            answering.state.door.set(None);
        }
        assert_eq!(
            *asked.borrow(),
            ["demo/q/a", "demo/q/**/*"],
            "the CONTROL as given, the other as given too"
        );
        answering.end();
    }
}

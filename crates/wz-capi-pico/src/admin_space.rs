// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! zenoh-pico's admin space (`Z_FEATURE_ADMIN_SPACE`): `zp_start_admin_space`,
//! `zp_stop_admin_space` and the documents they serve.
//!
//! ## The key space is pico's, not the wz runtime's
//!
//! The wz runtime has an admin space of its own (`adminspace-core`), and it
//! answers zenoh's layout, `@/<zid>/<whatami>/**`. A program that links this
//! ABI was written against pico's, which is a different tree, so this module
//! serves that one: a single queryable on `@/<zid>/pico/**`
//! (`vendor/zenoh-pico/src/api/admin_space.c` @
//! `// ke = _Z_KEYEXPR_AT / ZID / _Z_KEYEXPR_PICO / Z_KEYEXPR_STARSTAR`),
//! declared as pico's `z_declare_queryable` with no options declares it
//! (incomplete, answering remote queries only), and answering, for every key of
//! the table below that intersects the query, in this order:
//!
//! | key under `@/<zid>/` | document |
//! |---|---|
//! | `pico` | `{"session":SESSION}` |
//! | `pico/session` | `SESSION` = `{"zid","whatami","transports":[TRANSPORT]}` |
//! | `pico/session/transports` | `[TRANSPORT]` |
//! | `pico/session/transports/0` | `TRANSPORT` = `{"type","link","peers"}` |
//! | `pico/session/transports/0/peers` | `[PEER, ...]` |
//! | `pico/session/transports/0/peers/<peer zid>` | `PEER` = `{"zid","whatami"}` |
//!
//! (`vendor/zenoh-pico/src/api/admin_space.c` @
//! `static const _ze_admin_space_endpoint_t _ze_admin_space_pico_endpoints[] = {`).
//! Every reply is `application/json`, written without whitespace and escaped as
//! pico's encoder escapes (`vendor/zenoh-pico/src/utils/json_encoder.c` @
//! `static z_result_t _z_json_encoder_write_escaped_string(`), and every zid is
//! spelled as `z_id_to_string` spells it. A document pico cannot encode (a role
//! outside the three) is not sent, and neither is any document that contains it.
//!
//! ## The connectivity half is not served, because nothing can ask for it
//!
//! With `Z_FEATURE_CONNECTIVITY` pico's start also declares a queryable on
//! `@/<zid>/session/**` and publishes each transport and link event under the
//! same prefix, both `Z_LOCALITY_SESSION_LOCAL`. A session-local queryable is
//! never declared on the wire (`vendor/zenoh-pico/src/net/primitives.c` @
//! `if (_z_locality_allows_remote(allowed_origin)) {`), and the session's own
//! get reaches it only through the local delivery that
//! `Z_FEATURE_LOCAL_QUERYABLE` compiles in (`#if Z_FEATURE_LOCAL_QUERYABLE == 1`
//! in `_z_query`), as the events reach a subscriber only through
//! `Z_FEATURE_LOCAL_SUBSCRIBER`. Both switches are 0 in this ABI, as in
//! upstream's default, so in the configuration this ABI reproduces that half has
//! no observer and is left out; it becomes observable with the local arms
//! (open-debt item 914), and has to be served then.
//!
//! ## Where a wz session differs from the pico session the documents describe
//!
//! - pico has ONE transport and its peers; a wz session is a registry of faces.
//!   The transport's peers are the faces, and its link is the locator the
//!   session was opened on: the listen locator when there is one, as pico opens
//!   its transport there first.
//! - The link's `metadata` and `config` are always `{}`. pico parses the `?` and
//!   `#` parts of an endpoint into integer-keyed maps whose keys are each link
//!   type's own; an endpoint carrying neither (every plain `tcp/`, `udp/` and
//!   `tls/` locator) reports `{}` in pico too.
//! - A link kind pico does not have (QUIC, unixpipe, ...) reports its protocol
//!   name as its `type`, for which pico has no document.
//! - A query whose documents did not all leave is answered with one error behind those that did,
//!   so its asker tells a lost document from none; pico logs the refusal.

use alloc::sync::Arc;

use wz_capi_port::{QblId, QueryRow};
use wz_host_sync::{Mutex, MutexGuard};
use wz_session_core::face::FaceLinkRow;
use wz_session_core::json::escape_pieces;
use wz_session_core::keyexpr_match::keyexpr_intersects_text;
use wz_session_core::link::LinkKind;
use wz_session_core::locator_grammar::{split_byte, split_once_byte};
use wz_session_core::query_sink::{QueryRef, ReplyOut};
use wz_session_core::sample::EncodingHint;
use wz_session_core::text_out::{FixedText, PieceOut, SliceText};
use wz_session_core::WhatAmI;

use crate::ffi::guarded;
use crate::link_properties::pico_link_properties;
use crate::prelude::{String, ToOwned};
use crate::query::PlainQueryable;
use crate::result::{ZResult, Z_OK};
#[cfg(feature = "resource-snapshot")]
use crate::session::PicoSessionHandle;
use crate::session::{engine_held, session_of, z_loaned_session_t};
use crate::write_filter::PicoSession;
use crate::zid::zid_hex;

// ===========================================================================
// the per-session slot
// ===========================================================================

/// One session's admin space: which of its endpoints its documents report as the transport's
/// link, and the queryable while it runs (pico's `_admin_space_queryable_id`).
pub(crate) struct AdminSpaceSlot {
    transport: TransportEnd,
    running: Mutex<Option<Running>>,
}

/// Which endpoint of a session is its one transport's, the link pico's admin space reports
/// (`vendor/zenoh-pico/src/api/admin_space.c` @ `return _ze_admin_space_encode_link(je, common->_link);`):
/// the endpoint of the link that transport was opened on. pico opens it on the listen locator when
/// there is one, a group's included, and otherwise on the first connect locator that answers
/// (`vendor/zenoh-pico/src/net/session.c` @ `// First, try to open the optional listen locator.`
/// and @ `_Z_DEBUG("Successfully opened connect locator [%zu]: %.*s", i, (int)_z_string_len(locator),`).
/// Read from the session's own rows when the admin space starts, so the session keeps no copy of
/// the text.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum TransportEnd {
    /// The group the session joined by its listen or connect locator, the first of its groups.
    Group,
    /// The endpoint it listens on.
    Listen,
    /// The endpoint its dial role's link is up on: a connect locator that answered, or one its
    /// lookup found.
    Dial,
}

impl TransportEnd {
    /// The transport of a session that joined `group` and listens on `listen`, as pico opens it.
    pub(crate) fn of(group: Option<&str>, listen: Option<&str>) -> Self {
        match (group, listen) {
            (Some(_), _) => Self::Group,
            (None, Some(_)) => Self::Listen,
            (None, None) => Self::Dial,
        }
    }
}

/// The queryables a started admin space holds, retracted together when it stops
/// ([`Running::retract`]). A session that closes takes them with it, as zenoh-pico's close flushes
/// the session's queryables and forgets `_admin_space_queryable_id`
/// (`vendor/zenoh-pico/src/session/utils.c` @ `zn->_admin_space_queryable_id = 0;`), so a running
/// admin space let go of with its session's state, after the session's drive closed it, retracts
/// nothing.
struct Running {
    /// pico's own documents, at `@/<zid>/pico/**`.
    pico: PlainQueryable,
    /// wz's resource snapshot, at `zext/@/<zid>/snapshot`: under the extension root and not inside
    /// pico's tree, as the hosted admin space serves its own, so a query for pico's documents
    /// meets exactly the documents pico has.
    #[cfg(feature = "resource-snapshot")]
    snapshot: PlainQueryable,
}

impl Running {
    /// Retract both queryables from `engine`, the session they were declared on, which the
    /// admin space's own place, the session handle, reaches.
    fn retract(self, engine: &crate::session::EngineHold) {
        self.pico.retract(engine);
        #[cfg(feature = "resource-snapshot")]
        self.snapshot.retract(engine);
    }
}

impl AdminSpaceSlot {
    /// A stopped admin space whose transport is `transport`.
    pub(crate) fn new(transport: TransportEnd) -> Self {
        Self {
            transport,
            running: Mutex::new(None),
        }
    }

    fn running(&self) -> MutexGuard<'_, Option<Running>> {
        self.running.lock()
    }
}

/// Start the session's admin space (pico `zp_start_admin_space`).
///
/// Idempotent, as pico's is: a start while it runs returns `0` and declares
/// nothing more. A declaration the session refuses returns its error and leaves
/// the admin space stopped.
#[no_mangle]
pub unsafe extern "C" fn zp_start_admin_space(zs: *mut z_loaned_session_t) -> ZResult {
    guarded(|| {
        let handle = match session_of(zs) {
            Ok(found) => found,
            Err(code) => return code,
        };
        #[cfg(feature = "open-named")]
        if crate::behaviours::withheld(zs, crate::behaviours::ADMIN_SPACE) {
            return crate::result::ZEXT_ERR_BEHAVIOUR_UNNAMED;
        }
        let ext = &handle.ext;
        // Held across the declaration, as pico holds its admin-space mutex, so
        // two starts at once declare one queryable.
        let mut running = ext.admin_space.running();
        if running.is_some() {
            return Z_OK;
        }
        let identity = Identity {
            zid: zid_string(&handle.drive.zid()),
            mode: ext.mode,
            link: {
                let engine = crate::session::engine_ref(handle);
                match ext.admin_space.transport {
                    #[cfg(feature = "multicast-transport")]
                    TransportEnd::Group => engine.read_group(0, TransportLink::parse),
                    #[cfg(not(feature = "multicast-transport"))]
                    TransportEnd::Group => None,
                    TransportEnd::Listen => engine.read_listen(0, TransportLink::parse),
                    TransportEnd::Dial => engine.read_dialled(TransportLink::parse),
                }
                .flatten()
            },
        };
        let key = queryable_key(&identity.zid);
        #[cfg(feature = "resource-snapshot")]
        let snapshot_zid = identity.zid.clone();
        let answerer = Arc::new(Answerer {
            // Weak, as pico's query context is: the queryable lives in the
            // session, and a strong reference would keep the session alive
            // through its own declaration.
            session: crate::session::EngineHold::downgrade(engine_held(handle)),
            identity,
        });
        let sink = crate::query::shared_queryable(
            move |query: &QueryRef<'_>, row: QueryRow, _queryable: QblId| {
                answerer.answer(query, row)
            },
        );
        let pico = match PlainQueryable::declare(
            PicoSession::of(handle),
            &key,
            sink,
            wz_session_core::link_restriction::EntityLinks::ANY,
        ) {
            Ok(queryable) => queryable,
            Err(code) => return code,
        };
        // A refusal of the second declaration leaves the admin space stopped: `pico` is
        // retracted here, so the program is not left with half of one.
        #[cfg(feature = "resource-snapshot")]
        let snapshot = match declare_snapshot(handle, &snapshot_zid) {
            Ok(queryable) => queryable,
            Err(code) => {
                pico.retract(engine_held(handle));
                return code;
            }
        };
        *running = Some(Running {
            pico,
            #[cfg(feature = "resource-snapshot")]
            snapshot,
        });
        Z_OK
    })
}

/// Declare the queryable that serves the resource snapshot at `zext/@/<zid>/snapshot`
/// (`wz_session_core::wz_root::snapshot_key`), answering the latest snapshot the program has
/// taken (`zext_snapshot_poll`) and nothing before the first. There is no read permission in a
/// pico node's admin space, so every query that reaches the key is allowed to read it.
#[cfg(feature = "resource-snapshot")]
fn declare_snapshot(handle: &PicoSessionHandle, zid: &str) -> Result<PlainQueryable, ZResult> {
    let key = wz_session_core::wz_root::snapshot_key(zid);
    let declared = key.clone();
    // Weak, as the admin space's own queryable holds its session.
    let session = crate::session::EngineHold::downgrade(engine_held(handle));
    let sink = crate::query::shared_queryable(
        move |query: &QueryRef<'_>, row: QueryRow, _queryable: QblId| {
            // A session that is gone answers nothing, and nothing before the first snapshot.
            let (Some(engine), Some(body)) = (session.upgrade(), crate::snapshot::latest_json())
            else {
                return;
            };
            // The queryable is declared on this one key, so every query it is handed reaches it.
            let _ = wz_capi_port::answer_query(&*engine, row, query.keyexpr, &mut |out| {
                if !send_document(out, &key, &body) {
                    tell_missing(out);
                }
            });
        },
    );
    PlainQueryable::declare(
        PicoSession::of(handle),
        &declared,
        sink,
        wz_session_core::link_restriction::EntityLinks::ANY,
    )
}

/// Stop the session's admin space (pico `zp_stop_admin_space`): its queryable
/// is undeclared. Idempotent, as pico's is: a stop while it is stopped returns
/// `0`.
#[no_mangle]
pub unsafe extern "C" fn zp_stop_admin_space(zs: *mut z_loaned_session_t) -> ZResult {
    guarded(|| {
        let handle = match session_of(zs) {
            Ok(found) => found,
            Err(code) => return code,
        };
        // Taken out under the lock and retracted after it is released.
        let stopped = handle.ext.admin_space.running().take();
        if let Some(running) = stopped {
            running.retract(engine_held(handle));
        }
        Z_OK
    })
}

// ===========================================================================
// the answerer
// ===========================================================================

/// What the documents say about the session itself, fixed at the start.
struct Identity {
    /// The session's zid as `z_id_to_string` spells it.
    zid: String,
    /// The session's own role.
    mode: WhatAmI,
    /// The transport's link, or `None` when the session has no locator to
    /// report, in which case no document that contains the transport is sent.
    link: Option<TransportLink>,
}

/// The two parts of a locator pico's link document reports.
#[derive(Debug, PartialEq, Eq)]
struct TransportLink {
    protocol: String,
    address: String,
}

impl TransportLink {
    /// `<protocol>/<address>[?metadata][#config]`, as pico splits an endpoint.
    // Cut by bytes, as every reader of a locator's text cuts it: a search for a char links the
    // char searcher and its `memchr` for these cuts alone.
    fn parse(endpoint: &str) -> Option<Self> {
        let head = split_once_byte(endpoint, b'#').map_or(endpoint, |(head, _)| head);
        let head = split_once_byte(head, b'?').map_or(head, |(head, _)| head);
        let (protocol, address) = split_once_byte(head, b'/')?;
        if protocol.is_empty() || address.is_empty() {
            return None;
        }
        Some(Self {
            protocol: protocol.to_owned(),
            address: address.to_owned(),
        })
    }
}

/// The queryable's handler, shared by every face it is declared on.
struct Answerer {
    session: crate::session::EngineHandle,
    identity: Identity,
}

impl Answerer {
    /// Answer `query`, whose call's row is `row`, with every document it asks for.
    ///
    /// The documents are written before the query is answered, so the faces are read with no
    /// responder held, and into one area of the payload pools as long as they are
    /// ([`with_written`]): no document is kept on the heap, and none on the stack, whose frame
    /// would have to be as large as the most faces a session can have.
    fn answer(&self, query: &QueryRef<'_>, row: QueryRow) {
        // A session that is gone answers nothing, as pico drops the query of a
        // closed session.
        let Some(engine) = self.session.upgrade() else {
            return;
        };
        let faces = EngineRows(&engine);
        let write =
            |out: &mut dyn PieceOut| write_replies(out, &self.identity, &faces, query.keyexpr);
        answer_written(&write, &|answers| {
            // Each answer refused is told where it is written.
            let _ = wz_capi_port::answer_query(&*engine, row, query.keyexpr, answers);
        });
    }
}

/// What writes a query's answers into its responder.
type WritesAnswers<'a> = dyn FnMut(&mut dyn ReplyOut) + 'a;

/// Answer a query, through `answer`, with the records `write` writes ([`send_records`]), or with an
/// error where they could be written into no area ([`with_written`]).
fn answer_written(write: &dyn Fn(&mut dyn PieceOut), answer: &dyn Fn(&mut WritesAnswers<'_>)) {
    let written = with_written(write, |records| {
        answer(&mut |out| send_records(out, records));
    });
    if written.is_none() {
        wz_session_core::diag_error!("admin space: no memory for the documents a query asks for");
        answer(&mut tell_missing);
    }
}

/// How many times the documents are written before a query is left unanswered: once to count
/// them and once into an area of that length, and again for each time a face came up between the
/// last count and its write, which a session met while it answers only by a race.
const WRITES: usize = 3;

/// The text `write` writes, counted and then written into an area of the payload pools of that
/// length, handed to `use_text`; an empty text takes no area. A text that grew between its count
/// and its write (a face came up) is written again into an area of its new length, up to
/// [`WRITES`] times in all. `None` past them, and when the pools have no area that long.
fn with_written<R>(
    write: &dyn Fn(&mut dyn PieceOut),
    use_text: impl FnOnce(&str) -> R,
) -> Option<R> {
    let mut nothing = [0u8; 0];
    let mut counted = SliceText::new(&mut nothing);
    write(&mut counted);
    let mut room = match counted.finish() {
        Ok(_) => return Some(use_text("")),
        Err(over) => over.needed,
    };
    let mut use_text = Some(use_text);
    for _ in 1..WRITES {
        let written = crate::bytes::lend_area(room, |area| {
            let mut text = SliceText::new(area);
            write(&mut text);
            match text.finish() {
                Ok(text) => Ok(use_text.take().map(|use_text| use_text(text))),
                Err(over) => Err(over.needed),
            }
        })
        .ok()?;
        match written {
            Ok(used) => return used,
            Err(needed) => room = needed,
        }
    }
    None
}

/// The rows of a session's established faces, read one at a time where the session keeps them
/// (`wz_capi_port::SessionApi::face_link_at`), with no copy of them all. Named by a type
/// parameter: a build's one implementor is called directly, the tests' rows by their own.
trait FaceRows {
    /// The row at cursor `at`; `None` past the last.
    fn row_at(&self, at: usize) -> Option<FaceLinkRow>;
}

/// The faces of a session's engine.
struct EngineRows<'a>(&'a crate::session::Engine);

impl FaceRows for EngineRows<'_> {
    // Out of line: the answer's walk and its documents read each face through this one body.
    #[inline(never)]
    fn row_at(&self, at: usize) -> Option<FaceLinkRow> {
        wz_capi_port::SessionApi::face_link_at(self.0, at).map(|(row, _)| row)
    }
}

/// A peer of the transport, as the documents name it.
#[derive(Clone, Copy)]
struct Peer {
    zid: [u8; 16],
    /// The role as the raw 2-bit INIT wire form.
    whatami: u8,
}

impl Peer {
    /// The role pico's encoder writes; `None` for one outside the three, which it refuses.
    fn role(&self) -> Option<WhatAmI> {
        WhatAmI::from_wire(self.whatami)
    }
}

/// The transport's peers: one for each unicast face, read off the row of its first link. The
/// documents describe the unicast transport: a member of a joined group is a transport of its own,
/// which the C surface lists and these documents do not.
fn peers<F: FaceRows>(faces: &F) -> impl Iterator<Item = Peer> + '_ {
    let mut at = 0usize;
    core::iter::from_fn(move || {
        let row = faces.row_at(at)?;
        // No engine holds a row at `usize::MAX`, so the walk ends there.
        at = at.saturating_add(1);
        Some(row)
    })
    .filter(|row| row.link == 0 && !row.is_multicast)
    .map(|row| Peer {
        zid: row.zid,
        whatami: row.whatami,
    })
}

/// Send each record of `records` ([`write_replies`]) into `out`, in order, and an error behind them
/// where one was refused. A refusal keeps back none of the records after it, as pico goes on to its
/// next reply.
// Out of line: an answer of no record and one of records each had it laid out.
#[inline(never)]
fn send_records(out: &mut dyn ReplyOut, records: &str) {
    let mut whole = true;
    let mut fields = split_byte(records, 0);
    while let (Some(key), Some(body)) = (fields.next(), fields.next()) {
        whole &= send_document(out, key, body);
    }
    if !whole {
        tell_missing(out);
    }
}

/// Send the document `body` under `key` into `out`: whether it was taken, a refusal logged as pico
/// logs one (`vendor/zenoh-pico/src/api/admin_space.c` @
/// `_Z_ERROR("Failed to reply to admin space query on key expression: %.*s",`).
fn send_document(out: &mut dyn ReplyOut, key: &str, body: &str) -> bool {
    let sent = out.send(wz_session_core::query_sink::AnswerParts::keyed_encoded(
        key,
        body.as_bytes(),
        Some((&EncodingHint::APPLICATION_JSON).into()),
    ));
    if let Err(why) = &sent {
        wz_session_core::diag_error!("admin space: the document under {key} is not sent: {why}");
    }
    sent.is_ok()
}

/// What a query whose documents did not all leave is answered in their place.
const MISSING: &str = "admin space: a document could not be sent";

/// Tell the asker in `out` that a document is missing, which its answer would not show otherwise: the
/// query ends the same with fewer. A link that has no room for the error either leaves it untold.
fn tell_missing(out: &mut dyn ReplyOut) {
    let _ = out.send_err(wz_session_core::query_sink::ErrParts::new(
        None,
        None,
        MISSING.as_bytes(),
    ));
}

/// The longest key a document is answered under: the key of a peer's.
const KEY_BYTES: usize = "@/".len() + 32 + "/pico/session/transports/0/peers/".len() + 32;

/// Write every `(key, document)` pico answers a query on `query` with, in pico's order, into
/// `out` as records: the key, a zero byte, the document and a zero byte. Neither holds a zero byte
/// of its own (a key is the zid's digits and fixed text, a document escapes every control byte,
/// [`escape_pieces`]), so the records read back by splitting at them ([`send_records`]). Only a
/// key the query reaches has its document written, so a narrow query pays for the documents it
/// asked for and no others.
fn write_replies<F: FaceRows>(out: &mut dyn PieceOut, identity: &Identity, faces: &F, query: &str) {
    let base = |key: &mut FixedText<KEY_BYTES>, tail: &str| {
        put(key, "@/");
        put(key, &identity.zid);
        put(key, "/pico");
        put(key, tail);
    };
    // A document that holds a peer pico cannot encode is not sent, nor is one that holds the
    // transport when there is no link to report.
    let peers_written = peers(faces).all(|peer| peer.role().is_some());
    let transport = identity.link.as_ref().filter(|_| peers_written);

    let mut key = FixedText::<KEY_BYTES>::new();
    let mut each = |tail: &str, written: bool, depth: Depth| {
        if !written {
            return;
        }
        key.clear();
        base(&mut key, tail);
        if let Some(key) = reached(&key, query) {
            record(out, key, &|out: &mut dyn PieceOut| {
                tree_doc(out, depth, identity, transport, faces)
            });
        }
    };
    let with_transport = transport.is_some();
    each("", with_transport, Depth::Root);
    each("/session", with_transport, Depth::Session);
    each("/session/transports", with_transport, Depth::Transports);
    each("/session/transports/0", with_transport, Depth::Transport);
    each("/session/transports/0/peers", peers_written, Depth::Peers);
    for peer in peers(faces) {
        let Some(role) = peer.role() else {
            continue;
        };
        key.clear();
        base(&mut key, "/session/transports/0/peers/");
        put(&mut key, zid_text(&peer.zid).as_str());
        if let Some(key) = reached(&key, query) {
            record(out, key, &|out: &mut dyn PieceOut| {
                peer_doc(out, &peer.zid, role)
            });
        }
    }
}

/// The key `key` holds, when the whole of it was written and `query` reaches it.
fn reached<'k>(key: &'k FixedText<KEY_BYTES>, query: &str) -> Option<&'k str> {
    key.finish()
        .ok()
        .filter(|key| keyexpr_intersects_text(query, key))
}

/// Write one record of [`write_replies`]: `key`, then `document`, each closed by a zero byte.
fn record(out: &mut dyn PieceOut, key: &str, document: &dyn Fn(&mut dyn PieceOut)) {
    put(out, key);
    put(out, "\0");
    document(out);
    put(out, "\0");
}

/// Write `piece` into `out`. A sink that refuses it counts it ([`SliceText`],
/// [`FixedText`]), and the text is then refused whole, so there is nothing to do here.
// Out of line: every piece of every document is written through this one call, and the sink's
// write in line at each piece is the same code again.
#[inline(never)]
fn put(out: &mut dyn PieceOut, piece: &str) {
    out.put(piece);
}

/// Where in the tree of documents one starts: each depth's document holds the next one's whole,
/// so every document is the same text cut at its depth.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Depth {
    /// `{"session":SESSION}`.
    Root,
    /// `{"zid":..,"whatami":..,"transports":TRANSPORTS}`.
    Session,
    /// `[TRANSPORT]`: the C surface establishes unicast transports only, so one.
    Transports,
    /// `{"type":"unicast","link":LINK,"peers":PEERS}`.
    Transport,
    /// `[PEER, ...]`.
    Peers,
}

/// The document at `depth` ([`Depth`]), written by one body for every depth: the openings of
/// the depths above the peers down to `depth`, the peers, then the same depths' closings. A
/// document above the peers holds the transport, which is written only with `link`.
fn tree_doc<F: FaceRows>(
    out: &mut dyn PieceOut,
    depth: Depth,
    identity: &Identity,
    link: Option<&TransportLink>,
    faces: &F,
) {
    if depth == Depth::Root {
        put(out, "{\"session\":");
    }
    if depth <= Depth::Session {
        put(out, "{\"zid\":");
        escape_pieces(&identity.zid, out);
        put(out, ",\"whatami\":");
        escape_pieces(identity.mode.to_str(), out);
        put(out, ",\"transports\":");
    }
    if depth <= Depth::Transports {
        put(out, "[");
    }
    if depth <= Depth::Transport {
        put(out, "{\"type\":\"unicast\",\"link\":");
        if let Some(link) = link {
            link_doc(out, link);
        }
        put(out, ",\"peers\":");
    }
    peers_doc(out, faces);
    if depth <= Depth::Transport {
        put(out, "}");
    }
    if depth <= Depth::Transports {
        put(out, "]");
    }
    if depth <= Depth::Session {
        put(out, "}");
    }
    if depth == Depth::Root {
        put(out, "}");
    }
}

/// pico's link document (`_ze_admin_space_encode_link`), with the flow and
/// reliability pico's link of that kind reports.
fn link_doc(out: &mut dyn PieceOut, link: &TransportLink) {
    let (_, is_streamed, is_reliable) = pico_link_properties(link_kind(&link.protocol), 0);
    put(out, "{\"type\":");
    escape_pieces(&link.protocol, out);
    put(
        out,
        ",\"endpoint\":{\"locator\":{\"metadata\":{},\"protocol\":",
    );
    escape_pieces(&link.protocol, out);
    put(out, ",\"address\":");
    escape_pieces(&link.address, out);
    put(
        out,
        "},\"config\":{}},\"capabilities\":{\"transport\":\"unicast\",\"flow\":",
    );
    put(
        out,
        if is_streamed {
            "\"stream\""
        } else {
            "\"datagram\""
        },
    );
    put(out, ",\"is_reliable\":");
    put(out, if is_reliable { "true" } else { "false" });
    put(out, "}}");
}

/// The link kind a locator's protocol names, for the flags pico's link of that
/// kind reports; `None` for a protocol no wz link has. A protocol names the kind whose locators
/// carry its scheme and no metadata: `udp` and `quic` alone are the datagram and the stream link,
/// which the reliable and the datagram one are told apart from by their metadata.
fn link_kind(protocol: &str) -> Option<LinkKind> {
    LinkKind::ALL
        .iter()
        .copied()
        .find(|kind| kind.scheme() == protocol && kind.locator_metadata().is_empty())
}

/// `[PEER, ...]`, one per established face. A peer pico cannot encode is left out, which only a
/// face that came up after [`write_replies`] read the roles meets.
fn peers_doc<F: FaceRows>(out: &mut dyn PieceOut, faces: &F) {
    put(out, "[");
    let mut first = true;
    for peer in peers(faces) {
        let Some(role) = peer.role() else {
            continue;
        };
        if !first {
            put(out, ",");
        }
        first = false;
        peer_doc(out, &peer.zid, role);
    }
    put(out, "]");
}

/// `{"zid":..,"whatami":..}`.
fn peer_doc(out: &mut dyn PieceOut, zid: &[u8; 16], role: WhatAmI) {
    put(out, "{\"zid\":");
    escape_pieces(zid_text(zid).as_str(), out);
    put(out, ",\"whatami\":");
    escape_pieces(role.to_str(), out);
    put(out, "}");
}

/// A zid as `z_id_to_string` spells it, in place.
struct ZidText([u8; 32]);

impl ZidText {
    fn as_str(&self) -> &str {
        // The digits are ASCII.
        core::str::from_utf8(&self.0).unwrap_or_default()
    }
}

fn zid_text(zid: &[u8; 16]) -> ZidText {
    ZidText(zid_hex(zid))
}

/// The key the admin space's queryable is declared on, `@/<zid>/pico/**`
/// (`vendor/zenoh-pico/src/api/admin_space.c` @
/// `// ke = _Z_KEYEXPR_AT / ZID / _Z_KEYEXPR_PICO / Z_KEYEXPR_STARSTAR`), written a piece at a
/// time: a `format!` would link `core::fmt`'s writer into the library for this one key.
fn queryable_key(zid: &str) -> String {
    let mut key = String::new();
    key.push_str("@/");
    key.push_str(zid);
    key.push_str("/pico/**");
    key
}

/// A zid as `z_id_to_string` spells it, kept for the life of an admin space.
fn zid_string(zid: &[u8; 16]) -> String {
    zid_text(zid).as_str().to_owned()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::prelude::{format, Vec};
    use crate::result::{Z_EINVAL, Z_ERR_NULL};
    use core::cell::Cell;
    use wz_session_core::face::FaceSnapshot;

    impl FaceRows for &[FaceLinkRow] {
        fn row_at(&self, at: usize) -> Option<FaceLinkRow> {
            self.get(at).copied()
        }
    }

    /// Every `(key, document)` [`write_replies`] writes, read back from its records.
    fn replies(identity: &Identity, faces: &[FaceLinkRow], query: &str) -> Vec<(String, String)> {
        let mut records = String::new();
        write_replies(&mut records, identity, &faces, query);
        let fields: Vec<&str> = records.split_terminator('\0').collect();
        let (pairs, rest) = fields.as_chunks::<2>();
        assert!(rest.is_empty(), "a record without its document: {rest:?}");
        pairs
            .iter()
            .map(|[key, document]| ((*key).to_owned(), (*document).to_owned()))
            .collect()
    }

    /// What `write` writes.
    fn text(write: impl Fn(&mut dyn PieceOut)) -> String {
        let mut out = String::new();
        write(&mut out);
        out
    }

    const ZID: &str = "0123456789abcdef0123456789abcdef";

    fn identity(link: Option<&str>) -> Identity {
        Identity {
            zid: ZID.to_owned(),
            mode: WhatAmI::Peer,
            link: link.and_then(TransportLink::parse),
        }
    }

    /// The row of a face whose zid is `first` followed by zeros, of wire role `whatami`.
    fn face(first: u8, whatami: u8) -> FaceLinkRow {
        let mut zid = [0u8; 16];
        zid[0] = first;
        FaceLinkRow::of_face_alone(&FaceSnapshot {
            zid,
            whatami,
            is_qos: false,
            is_multicast: false,
            is_shm: false,
            links: wz_session_core::face::FaceLinks::new(),
            closed_whole: false,
        })
    }

    fn keys(replies: &[(String, String)]) -> Vec<&str> {
        replies.iter().map(|(k, _)| k.as_str()).collect()
    }

    #[test]
    fn the_whole_tree_answers_in_picos_order() {
        let faces = [face(0x0a, 2)];
        let got = replies(
            &identity(Some("tcp/127.0.0.1:7447")),
            &faces,
            &format!("@/{ZID}/pico/**"),
        );
        let expected = [
            format!("@/{ZID}/pico"),
            format!("@/{ZID}/pico/session"),
            format!("@/{ZID}/pico/session/transports"),
            format!("@/{ZID}/pico/session/transports/0"),
            format!("@/{ZID}/pico/session/transports/0/peers"),
            format!("@/{ZID}/pico/session/transports/0/peers/0000000000000000000000000000000a"),
        ];
        assert_eq!(
            keys(&got),
            expected.iter().map(String::as_str).collect::<Vec<_>>()
        );
    }

    /// Each document of the tree is the one below it whole, in pico's punctuation: the root is
    /// the session, the session the transports, the transports the transport and the transport the
    /// peers, each wrapped as pico's encoder writes it. Turned red by a depth of `tree_doc` that
    /// opens or closes another depth's text than its own.
    #[test]
    fn each_document_holds_the_one_below_it_whole() {
        let faces = [face(0x0a, 2), face(0x0b, 1)];
        let got = replies(
            &identity(Some("tcp/127.0.0.1:7447")),
            &faces,
            &format!("@/{ZID}/pico/**"),
        );
        let doc = |at: usize| got[at].1.as_str();
        assert_eq!(doc(0), format!("{{\"session\":{}}}", doc(1)));
        assert_eq!(
            doc(1),
            format!(
                "{{\"zid\":\"{ZID}\",\"whatami\":\"peer\",\"transports\":{}}}",
                doc(2)
            )
        );
        assert_eq!(doc(2), format!("[{}]", doc(3)));
        assert!(doc(3).starts_with("{\"type\":\"unicast\",\"link\":{\"type\":\"tcp\""));
        assert!(doc(3).ends_with(&format!(",\"peers\":{}}}", doc(4))));
        assert_eq!(doc(4), format!("[{},{}]", doc(5), doc(6)));
    }

    #[test]
    fn the_root_document_is_picos_byte_for_byte() {
        let faces = [face(0x0a, 2)];
        let got = replies(
            &identity(Some("tcp/127.0.0.1:7447")),
            &faces,
            &format!("@/{ZID}/pico"),
        );
        // pico renders the zid byte-reversed: 0x0a first is "...0a" last.
        let peer_zid = "0000000000000000000000000000000a";
        let expected = format!(
            "{{\"session\":{{\"zid\":\"{ZID}\",\"whatami\":\"peer\",\"transports\":[{{\"type\":\"unicast\",\
             \"link\":{{\"type\":\"tcp\",\"endpoint\":{{\"locator\":{{\"metadata\":{{}},\"protocol\":\"tcp\",\
             \"address\":\"127.0.0.1:7447\"}},\"config\":{{}}}},\"capabilities\":{{\"transport\":\"unicast\",\
             \"flow\":\"stream\",\"is_reliable\":true}}}},\"peers\":[{{\"zid\":\"{peer_zid}\",\
             \"whatami\":\"client\"}}]}}]}}}}"
        );
        assert_eq!(got.len(), 1, "only the exact key intersects an exact query");
        assert_eq!(got[0].1, expected);
    }

    #[test]
    fn an_exact_query_reaches_only_its_own_key() {
        let got = replies(
            &identity(Some("tcp/127.0.0.1:7447")),
            &[face(1, 1)],
            &format!("@/{ZID}/pico/session/transports/0/peers"),
        );
        let expected = format!("@/{ZID}/pico/session/transports/0/peers");
        assert_eq!(keys(&got), [expected.as_str()]);
        assert_eq!(
            got[0].1,
            "[{\"zid\":\"00000000000000000000000000000001\",\"whatami\":\"peer\"}]"
        );
    }

    #[test]
    fn another_sessions_key_space_is_not_answered() {
        let got = replies(
            &identity(Some("tcp/127.0.0.1:7447")),
            &[face(1, 1)],
            "@/ffffffffffffffffffffffffffffffff/pico/**",
        );
        assert!(got.is_empty(), "{got:?}");
        let got = replies(
            &identity(Some("tcp/127.0.0.1:7447")),
            &[],
            &format!("@/{ZID}/session/**"),
        );
        assert!(
            got.is_empty(),
            "the connectivity half is not served: {got:?}"
        );
    }

    #[test]
    fn a_role_pico_cannot_encode_drops_every_document_that_holds_it() {
        // 0b11 is the reserved wire role.
        let faces = [face(1, 1), face(2, 3)];
        let got = replies(
            &identity(Some("tcp/127.0.0.1:7447")),
            &faces,
            &format!("@/{ZID}/pico/**"),
        );
        let good = format!(
            "@/{ZID}/pico/session/transports/0/peers/{}",
            zid_string(&faces[0].zid)
        );
        assert_eq!(keys(&got), [good.as_str()]);
    }

    #[test]
    fn without_a_transport_link_only_the_peer_documents_answer() {
        let faces = [face(1, 0)];
        let got = replies(&identity(None), &faces, &format!("@/{ZID}/pico/**"));
        let peers = format!("@/{ZID}/pico/session/transports/0/peers");
        let peer = format!("{peers}/{}", zid_string(&faces[0].zid));
        assert_eq!(keys(&got), [peers.as_str(), peer.as_str()]);
        assert_eq!(
            got[1].1,
            "{\"zid\":\"00000000000000000000000000000001\",\"whatami\":\"router\"}"
        );
    }

    /// A [`ReplyOut`] that keeps the key and the payload of each answer it is handed, but for one
    /// under the key it refuses, and the payload of each error.
    #[derive(Default)]
    struct KeyTap {
        refuses: Option<&'static str>,
        sent: Vec<(String, Vec<u8>)>,
        errors: Vec<Vec<u8>>,
    }

    impl ReplyOut for KeyTap {
        fn send(
            &mut self,
            parts: wz_session_core::query_sink::AnswerParts<'_>,
        ) -> Result<(), wz_session_core::query_sink::ReplyError> {
            if self.refuses.is_some_and(|key| parts.key == Some(key)) {
                return Err(wz_session_core::query_sink::ReplyError::NoRoom);
            }
            let payload = parts.body.bytes().unwrap_or_default().to_vec();
            self.sent
                .push((parts.key.unwrap_or_default().to_owned(), payload));
            Ok(())
        }
        fn send_err(
            &mut self,
            parts: wz_session_core::query_sink::ErrParts<'_>,
        ) -> Result<(), wz_session_core::query_sink::ReplyError> {
            self.errors.push(parts.payload.to_vec());
            Ok(())
        }
        fn with_responder(&mut self, _zid: &[u8], _eid: u32) {}
        fn clear_responder(&mut self) {}
        fn responder(&self) -> Option<(&[u8], u32)> {
            None
        }
    }

    /// Each record is sent as its key and its document, in order, and a key with no document
    /// after it sends nothing. Turned red by records cut anywhere but at their zero bytes.
    #[test]
    fn the_records_are_sent_as_their_keys_and_documents() {
        let mut out = KeyTap::default();
        send_records(&mut out, "@/a\0{\"x\":1}\0@/b\0{}\0@/c");
        assert_eq!(
            out.sent,
            [
                ("@/a".to_owned(), b"{\"x\":1}".to_vec()),
                ("@/b".to_owned(), b"{}".to_vec()),
            ]
        );
        assert!(out.errors.is_empty(), "every document was taken");
    }

    /// A document that is refused keeps back none after it, and the asker is told behind them, once,
    /// that its answer is short. Turned red by a refusal let go of with nothing said
    /// (`send_records`), by one error for each, and by a walk that ends at the first.
    #[test]
    fn a_refused_document_is_told_to_the_asker_behind_the_others() {
        let mut out = KeyTap {
            refuses: Some("@/a"),
            ..KeyTap::default()
        };
        send_records(&mut out, "@/a\0{}\0@/a\0{}\0@/b\0{}\0");
        assert_eq!(out.sent, [("@/b".to_owned(), b"{}".to_vec())]);
        assert_eq!(out.errors, [MISSING.as_bytes().to_vec()]);
    }

    /// A query whose documents could be written into no area is answered with an error and not with
    /// an end that reads as an admin space of no documents; one whose documents were written is
    /// answered with them alone. Turned red by an answer let go of where the text grew at each write
    /// (`answer_written`).
    #[test]
    fn documents_that_find_no_area_are_answered_with_an_error() {
        let calls = Cell::new(0usize);
        for grows in [false, true] {
            let tap = core::cell::RefCell::new(KeyTap::default());
            calls.set(0);
            answer_written(
                &|out: &mut dyn PieceOut| {
                    let call = calls.get();
                    calls.set(call + 1);
                    put(out, "@/a\0");
                    for _ in 0..=(if grows { call } else { 0 }) {
                        put(out, "a");
                    }
                    put(out, "\0");
                },
                &|answers| answers(&mut *tap.borrow_mut()),
            );
            let tap = tap.into_inner();
            assert_eq!(tap.sent.len(), usize::from(!grows), "grows {grows}");
            assert_eq!(tap.errors.len(), usize::from(grows), "grows {grows}");
        }
    }

    /// The transport's endpoint is the one pico opens its transport on: a joined group's, else the
    /// listen locator's, else the dial role's link that answered, never a connect locator that
    /// did not. Turned red by a listen locator reported past a group, or a stated connect
    /// locator chosen in place of the dialled link.
    #[test]
    fn the_transport_is_the_endpoint_pico_opens_it_on() {
        let group = Some("udp/224.0.0.224:7447#iface=lo");
        let listen = Some("tcp/0.0.0.0:7447");
        assert_eq!(TransportEnd::of(group, listen), TransportEnd::Group);
        assert_eq!(TransportEnd::of(group, None), TransportEnd::Group);
        assert_eq!(TransportEnd::of(None, listen), TransportEnd::Listen);
        assert_eq!(TransportEnd::of(None, None), TransportEnd::Dial);
    }

    #[test]
    fn an_endpoint_splits_as_picos_does() {
        assert_eq!(
            TransportLink::parse("udp/10.0.0.1:7447?iface=lo#rel=1"),
            Some(TransportLink {
                protocol: "udp".to_owned(),
                address: "10.0.0.1:7447".to_owned(),
            })
        );
        assert_eq!(
            TransportLink::parse("tcp/10.0.0.1:7447#rel=1?iface=lo"),
            Some(TransportLink {
                protocol: "tcp".to_owned(),
                address: "10.0.0.1:7447".to_owned(),
            }),
            "the head ends at the first of the two, a config before a metadata"
        );
        assert_eq!(TransportLink::parse("no-separator"), None);
        assert_eq!(TransportLink::parse("/127.0.0.1:7447"), None);
        assert_eq!(TransportLink::parse("tcp/"), None);
    }

    #[test]
    fn a_link_reports_the_flags_of_picos_link_of_that_kind() {
        let link = |endpoint: &str| {
            let link = TransportLink::parse(endpoint).unwrap();
            text(|out| link_doc(out, &link))
        };
        let udp = link("udp/10.0.0.1:7447");
        assert!(
            udp.contains("\"flow\":\"datagram\",\"is_reliable\":false"),
            "{udp}"
        );
        let ws = link("ws/10.0.0.1:7447");
        assert!(
            ws.contains("\"flow\":\"datagram\",\"is_reliable\":true"),
            "{ws}"
        );
        let quic = link("quic/10.0.0.1:7447");
        assert!(quic.starts_with("{\"type\":\"quic\""), "{quic}");
    }

    #[test]
    fn strings_are_escaped_as_picos_encoder_escapes() {
        let mut out = String::new();
        escape_pieces("a\"b\\c\u{08}\u{0c}\n\r\t\u{01}\u{1f}\u{7f}é", &mut out);
        assert_eq!(out, "\"a\\\"b\\\\c\\b\\f\\n\\r\\t\\u0001\\u001f\u{7f}é\"");
    }

    /// A face's later links and a member of a joined group name no peer of their own: the peers
    /// are the unicast faces, one each.
    #[test]
    fn a_peer_is_a_unicast_face_named_once() {
        let first = face(1, 1);
        let second_link = FaceLinkRow {
            link: 1,
            links: 2,
            ..first
        };
        let member = FaceLinkRow {
            is_multicast: true,
            ..face(2, 1)
        };
        let rows = [first, second_link, member];
        let got = replies(&identity(None), &rows, &format!("@/{ZID}/pico/**"));
        let peers = format!("@/{ZID}/pico/session/transports/0/peers");
        let peer = format!("{peers}/{}", zid_string(&first.zid));
        assert_eq!(keys(&got), [peers.as_str(), peer.as_str()]);
        assert_eq!(
            got[0].1,
            "[{\"zid\":\"00000000000000000000000000000001\",\"whatami\":\"peer\"}]"
        );
    }

    /// The documents are counted, then written whole into an area of that length; an empty text
    /// takes none.
    #[test]
    fn a_text_is_counted_then_written_whole_into_an_area_of_its_length() {
        let long: String = core::iter::repeat_n('x', 1000).collect();
        let got = with_written(&|out: &mut dyn PieceOut| put(out, &long), |text: &str| {
            text.to_owned()
        });
        assert_eq!(got.as_deref(), Some(long.as_str()));
        assert_eq!(
            with_written(&|_: &mut dyn PieceOut| {}, |text: &str| text.len()),
            Some(0)
        );
    }

    /// A text that grew between its count and its write (a face came up) is written again at its
    /// new length; one that grows at every write is not answered.
    #[test]
    fn a_text_that_grows_after_its_count_is_written_again_at_its_new_length() {
        let calls = Cell::new(0usize);
        let grows_once = |out: &mut dyn PieceOut| {
            let call = calls.get();
            calls.set(call + 1);
            put(out, if call == 0 { "ab" } else { "abc" });
        };
        assert_eq!(
            with_written(&grows_once, |text: &str| text.to_owned()).as_deref(),
            Some("abc")
        );
        calls.set(0);
        let grows_always = |out: &mut dyn PieceOut| {
            let call = calls.get();
            calls.set(call + 1);
            for _ in 0..=call {
                put(out, "a");
            }
        };
        assert_eq!(
            with_written(&grows_always, |text: &str| text.to_owned()),
            None
        );
        assert_eq!(
            calls.get(),
            WRITES,
            "counted once and written at most twice"
        );
    }

    /// The queryable is declared on pico's key for the admin space, byte for byte
    /// (`vendor/zenoh-pico/src/api/admin_space.c` @
    /// `// ke = _Z_KEYEXPR_AT / ZID / _Z_KEYEXPR_PICO / Z_KEYEXPR_STARSTAR`). Turned red by a key
    /// that drops a separator, the `pico` chunk or the wildcard.
    #[test]
    fn the_queryable_is_declared_on_picos_key() {
        assert_eq!(
            queryable_key(ZID),
            "@/0123456789abcdef0123456789abcdef/pico/**"
        );
    }

    /// The transport document of a session opened on an endpoint with metadata and config is
    /// pico's byte for byte: the locator's `?` and `#` parts are left out of its address, and a
    /// UDP link reports pico's datagram flags. Turned red by an address that keeps the metadata, a
    /// protocol cut short, or a document whose punctuation differs from pico's encoder's.
    #[test]
    fn a_transport_document_is_picos_byte_for_byte() {
        let got = replies(
            &identity(Some("udp/10.0.0.1:7447?iface=lo#rel=1")),
            &[face(1, 1)],
            &format!("@/{ZID}/pico/session/transports/0"),
        );
        assert_eq!(got.len(), 1, "only the exact key intersects an exact query");
        assert_eq!(
            got[0].1,
            "{\"type\":\"unicast\",\"link\":{\"type\":\"udp\",\"endpoint\":{\"locator\":\
             {\"metadata\":{},\"protocol\":\"udp\",\"address\":\"10.0.0.1:7447\"},\"config\":{}},\
             \"capabilities\":{\"transport\":\"unicast\",\"flow\":\"datagram\",\"is_reliable\":false}},\
             \"peers\":[{\"zid\":\"00000000000000000000000000000001\",\"whatami\":\"peer\"}]}"
        );
    }

    /// A link's protocol names the kind of its scheme whose locators carry no metadata, and a
    /// protocol no kind has names none. Turned red by a kind read with its metadata (`udp` read
    /// as the reliable link, `quic` as the datagram one) or by a scheme no kind writes named.
    #[test]
    fn a_protocol_names_the_kind_of_its_scheme_that_carries_no_metadata() {
        for (protocol, kind) in [
            ("tcp", Some(LinkKind::Tcp)),
            ("udp", Some(LinkKind::Udp)),
            ("tls", Some(LinkKind::Tls)),
            ("ws", Some(LinkKind::Ws)),
            ("serial", Some(LinkKind::Serial)),
            ("quic", Some(LinkKind::Quic)),
            ("unixpipe", Some(LinkKind::Unixpipe)),
            ("unixsock-stream", Some(LinkKind::UnixsockStream)),
            ("vsock", Some(LinkKind::Vsock)),
            ("quic-datagram", None),
            ("reth", None),
            ("", None),
        ] {
            assert_eq!(link_kind(protocol), kind, "{protocol}");
        }
        #[cfg(wz_core_dtls)]
        assert_eq!(link_kind("dtls"), Some(LinkKind::Dtls));
        #[cfg(not(wz_core_dtls))]
        assert_eq!(link_kind("dtls"), None);
    }

    /// Turned red by a door that answers a loan of no session as a null pointer.
    #[test]
    fn a_null_session_and_a_loan_of_none_are_refused_apart_by_both_doors() {
        let mut empty = core::mem::MaybeUninit::<crate::session::z_owned_session_t>::uninit();
        // SAFETY: the empty session is written before it is read; a null pointer and a loan holding
        // no session are what the doors refuse.
        unsafe {
            crate::session::z_internal_session_null(empty.as_mut_ptr());
            let mut empty = empty.assume_init();
            assert_eq!(zp_start_admin_space(std::ptr::null_mut()), Z_ERR_NULL);
            assert_eq!(zp_stop_admin_space(std::ptr::null_mut()), Z_ERR_NULL);
            let loaned = crate::session::z_session_loan_mut(&mut empty);
            assert_eq!(zp_start_admin_space(loaned), Z_EINVAL);
            assert_eq!(zp_stop_admin_space(loaned), Z_EINVAL);
        }
    }
}

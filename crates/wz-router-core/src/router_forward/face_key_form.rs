// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! What the router reads of a face's link to resolve the keys its peer sends and to name the keys
//! it sends that peer: the key ids every node of the deployment shares, as the link holds them,
//! and the link's key-wire form (`docs/design/router-face-key-form.md`).
//!
//! It is read when the face registers, and kept on the face's runtime, which every version
//! of the tables and every route that holds the face share: the engine installs a link's key ids
//! before the link carries anything, so they do not change while the face is up. Whether the peer
//! holds them is the link's to say, from what it lost of the peer and from what the router tells it
//! the peer named and declared, and the face follows its word (`FaceKeyForm::take`), but that a
//! peer no one vouches for is read by no number at all over a link that may lose one.
//!
//! The tables keep every key as text, and the router builds what it sends under the literal; only
//! the last step toward a face names the key by the dictionary, where the face's form is `shared`
//! and its peer, no router, announced the same dictionary. `declared` and `literal` are one form
//! for the router, which declares no key expression: what it sends under `declared`, and to a peer
//! that announced no dictionary and would have to be declared each id first, is the literal.

use std::sync::atomic::{AtomicU8, Ordering};

use wz_codecs::wireexpr::{WireexprFrom, WireexprOwned, WireexprOwnedVariant, WireexprStorage};
use wz_session_core::driver_loop::{DictionaryRead, KeyTableReading};
use wz_session_core::encoded_push::{EncodedPush, PushHead};
use wz_session_core::interest_build::interest_body_mut;
use wz_session_core::network_message::NetworkMessage;
use wz_session_core::policy::KeyWireForm;
use wz_session_core::shared_key_ids::{
    reply_key, KeyIds, KeyNaming, KeyWire, LinkKeys, ReplyKey, RequestKey,
};
use wz_session_core::transport_profile::owned::DeclareOwnedVariant;
use wz_session_core::wireexpr_build::{aliased_wireexpr, MAPPING_FLAG, NAMED_FLAG};
use wz_session_core::wireexpr_resolve::id_and_suffix;

/// The key ids of one face's link and how the router names a key to it, fixed while the face is
/// up but for which of the peer's ids are read in them ([`Self::take`]).
pub(super) struct FaceKeyForm {
    /// The dictionary the link holds: an id the peer sends that its own declarations on the link
    /// do not hold is read in it where the link says its peer holds it too
    /// (`KeyTableReading::dictionary`).
    ids: Option<KeyIds>,
    /// Whether a key sent to the face is named by the dictionary: the link's form is `shared`
    /// (`LinkKeys::naming`), the peer announced that dictionary (`LinkKeys::may_hold`), and it did not
    /// announce itself a router, which keeps the mappings it was declared and is sent the declared
    /// form (the rule of `wz_session_core::shared_key_ids`).
    names_by_ids: bool,
    /// Which ids of the peer's are read in the dictionary, a `DictionaryRead`. Written by what the face
    /// brings, read by every key it sends.
    read: AtomicU8,
}

impl FaceKeyForm {
    /// The form of a face whose link knows `keys`, `None` for a face that holds no link, and
    /// whose peer announced itself a router when `peer_is_router`.
    pub(super) fn of(keys: Option<LinkKeys>, peer_is_router: bool) -> Self {
        let shared = keys
            .as_ref()
            .is_some_and(|keys| keys.naming() == KeyNaming(KeyWireForm::Shared));
        let may_hold = keys.as_ref().is_some_and(LinkKeys::may_hold);
        let read = keys.as_ref().map_or(DictionaryRead::Unread, |keys| {
            if keys.reads_while_whole() && !keys.reads_by_ids() {
                DictionaryRead::Ours
            } else {
                keys.dictionary_read()
            }
        });
        let ids = keys.and_then(|keys| keys.ids().cloned());
        Self {
            names_by_ids: shared && !may_hold && !peer_is_router && ids.is_some(),
            read: AtomicU8::new(read as u8),
            ids,
        }
    }

    /// Which ids of the peer's are read in the dictionary.
    pub(super) fn read(&self) -> DictionaryRead {
        use DictionaryRead::{Every, Ours, Said, Unread, Vouched};
        let read = self.read.load(Ordering::Relaxed);
        [Every, Vouched, Said, Unread]
            .into_iter()
            .find(|known| *known as u8 == read)
            .unwrap_or(Ours)
    }

    /// Whether a peer read as `read` has still to show that it holds the dictionary: its numbers are read
    /// on its link's having lost none, or on the word of the deployment (`LinkKeys::hear_number`).
    fn is_unshown(read: u8) -> bool {
        read == DictionaryRead::Vouched as u8 || read == DictionaryRead::Said as u8
    }

    /// Whether the peer has still to show by a number that it holds the dictionary.
    pub(super) fn awaits_number(&self) -> bool {
        Self::is_unshown(self.read.load(Ordering::Relaxed))
    }

    /// Take the `reading` the face's link answered a number the peer used with, or told of as it lost a
    /// message: of a peer that had shown nothing yet. Links joined to one face are read side by side, so
    /// an answer may come behind another that settled it, which stands.
    pub(super) fn take(&self, reading: KeyTableReading) {
        let read = reading.dictionary() as u8;
        // An error says the peer was settled.
        let _ = self
            .read
            .try_update(Ordering::Relaxed, Ordering::Relaxed, |now| {
                Self::is_unshown(now).then_some(read)
            });
    }

    /// Take the `reading` the face's link answered a declaration of the peer's against the dictionary
    /// with, which stands against all it showed.
    pub(super) fn take_against(&self, reading: KeyTableReading) {
        self.read
            .store(reading.dictionary() as u8, Ordering::Relaxed);
    }

    /// Take the `reading` a link of the face told of as it lost a message of the peer's
    /// (`LinkKeys::miss`), which ends what is read on the peer's silence alone. One joined to the
    /// face's own was told nothing of what the peer showed.
    pub(super) fn take_loss(&self, reading: KeyTableReading) {
        if reading.dictionary() == DictionaryRead::Ours {
            self.take(reading);
        }
    }

    /// The dictionary, when the face's link holds one.
    pub(super) fn ids(&self) -> Option<&KeyIds> {
        self.ids.as_ref()
    }

    /// The dictionary the keys sent to the face are named by, `None` for a face sent every key
    /// whole.
    pub(super) fn naming_ids(&self) -> Option<&KeyIds> {
        self.ids.as_ref().filter(|_| self.names_by_ids())
    }

    /// Whether the keys sent to the face are named by the dictionary.
    pub(super) fn names_by_ids(&self) -> bool {
        self.names_by_ids
    }

    /// `msg` with its key named as the face is sent it: a literal key of a Push, a Request, a
    /// declaration or an Interest, by the dictionary's id that costs fewest bytes
    /// ([`KeyIds::shared_wire`]), when the face names keys by it; anything else as it is. A
    /// Response is named only as the mirror of its query ([`AskedKey::reply_key`]), as a
    /// session names its replies.
    pub(super) fn name(&self, msg: &mut NetworkMessage) {
        if let Some(ids) = self.naming_ids() {
            name_message(ids, msg);
        }
    }

    /// The key a Request on `body`, which resolved to `key`, arrived under, when a reply on that
    /// key is to mirror it: the face names keys by the dictionary and the Request named one of
    /// its ids. A reply mirrors only such a query, as `LinkKeys::note_request` keeps one.
    pub(super) fn asked_key<S: WireexprStorage>(
        &self,
        body: &WireexprOwnedVariant<S>,
        key: &str,
    ) -> Option<crate::linkstate_pending::AskedKey> {
        let ids = self.naming_ids()?;
        let (id, suffix) = id_and_suffix(body);
        if id == 0 || !ids.reserves(id) {
            return None;
        }
        Some(crate::linkstate_pending::AskedKey {
            id,
            suffix: suffix.map(String::from),
            sender_mapping: matches!(body, WireexprOwnedVariant::WireexprLocal(_)),
            key: String::from(key),
        })
    }
}

/// The head a fan-out's Push is sent under to the faces that name keys by one dictionary: made
/// once for the fan-out, since the key and the dictionary are the same for each such face.
pub(super) struct NamedHead {
    /// The dictionary the head was made for.
    ids: KeyIds,
    /// The head, `None` where the dictionary names the key no cheaper than the literal, which
    /// the encoded Push already carries.
    head: Option<PushHead>,
}

impl NamedHead {
    /// The head of `encoded`, whose key is `key`, under the dictionary `ids`.
    pub(super) fn of(ids: &KeyIds, encoded: &EncodedPush, key: &str) -> Self {
        let head = match ids.shared_wire(key) {
            KeyWire::Shared { id, suffix } => {
                aliased_wireexpr::<wz_session_core::wire::WireStorage>(id, suffix, true)
                    .ok()
                    .map(|named| encoded.head_for(&named))
            }
            KeyWire::Declared | KeyWire::Literal => None,
        };
        Self {
            ids: ids.clone(),
            head,
        }
    }

    /// The head for a face that names keys by `ids`.
    pub(super) fn for_ids(&self, ids: &KeyIds) -> HeadFor<'_> {
        match &self.head {
            _ if !self.ids.is(ids) => HeadFor::Foreign,
            Some(head) => HeadFor::Named(head),
            None => HeadFor::Literal,
        }
    }
}

/// What a face of a fan-out is sent under ([`NamedHead::for_ids`]).
pub(super) enum HeadFor<'h> {
    /// The literal the encoded Push carries.
    Literal,
    /// This head, in place of the encoded one.
    Named(&'h PushHead),
    /// Nothing made for it: the face's dictionary is another than the head's, and the face is
    /// sent a message of its own, named as it goes.
    Foreign,
}

impl crate::linkstate_pending::AskedKey {
    /// How a reply on `reply` names its key to the querier: mirrored, the query's id and rest
    /// with the `M` bit turned, when `reply` is the key the query named; the literal otherwise.
    pub(super) fn reply_key<'r>(&self, reply: &'r str) -> ReplyKey<'r> {
        let request = RequestKey {
            id: self.id,
            suffix: self.suffix.as_deref(),
            sender_mapping: self.sender_mapping,
        };
        reply_key(
            KeyNaming::of(KeyWireForm::Shared),
            request,
            &self.key,
            reply,
        )
    }
}

/// [`FaceKeyForm::name`] under the dictionary `ids`.
fn name_message(ids: &KeyIds, msg: &mut NetworkMessage) {
    match msg {
        NetworkMessage::Push(push) => name_key(ids, &mut push.keyexpr, &mut push.header),
        NetworkMessage::Request(request) => {
            name_key(ids, &mut request.keyexpr, &mut request.header)
        }
        NetworkMessage::Declare(declare) => match &mut declare.body {
            DeclareOwnedVariant::CodecZenohDeclSubscriber(d) => {
                name_key(ids, &mut d.keyexpr, &mut d.header)
            }
            DeclareOwnedVariant::CodecZenohDeclQueryable(d) => {
                name_key(ids, &mut d.keyexpr, &mut d.header)
            }
            DeclareOwnedVariant::CodecZenohDeclToken(d) => {
                name_key(ids, &mut d.keyexpr, &mut d.header)
            }
            // An undeclaration names its declaration by id, or its key as a literal extension
            // every receiver reads; a definition of a key expression the router never sends.
            _ => {}
        },
        NetworkMessage::Interest(interest) => {
            if let Some(body) = interest_body_mut(&mut interest.header_c_or_f) {
                if let Some(keyexpr) = body.keyexpr.as_option_mut() {
                    name_key(ids, keyexpr, &mut body.header);
                }
            }
        }
        _ => {}
    }
}

/// `keyexpr`, a literal, named by the dictionary `ids` in the sender's space, and `header`'s
/// `N` and `M` flags with it: `N` exactly where a rest follows the id, `M` set. A key the
/// dictionary names no cheaper than the literal, an id, and a rest the field cannot hold are left
/// as they are.
fn name_key<S: WireexprStorage + for<'x> WireexprFrom<'x>>(
    ids: &KeyIds,
    keyexpr: &mut WireexprOwned<S>,
    header: &mut u8,
) {
    let named = match id_and_suffix(&keyexpr.body) {
        (0, Some(key)) => match ids.shared_wire(key) {
            KeyWire::Shared { id, suffix } => aliased_wireexpr::<S>(id, suffix, true)
                .ok()
                .map(|named| (named, suffix.is_some())),
            KeyWire::Declared | KeyWire::Literal => None,
        },
        _ => None,
    };
    if let Some((named, has_rest)) = named {
        *keyexpr = named;
        *header = (*header & !NAMED_FLAG) | MAPPING_FLAG | if has_rest { NAMED_FLAG } else { 0 };
    }
}

/// An id of the dictionary in a test's expectation, as the wire carries it.
#[cfg(test)]
pub(super) fn wire_key_of(
    msg: &NetworkMessage,
) -> Option<(wz_session_core::wire_id::ExprId, Option<String>, bool)> {
    fn of<S: WireexprStorage>(
        keyexpr: &WireexprOwned<S>,
    ) -> (wz_session_core::wire_id::ExprId, Option<String>, bool) {
        let (id, suffix) = id_and_suffix(&keyexpr.body);
        (
            id,
            suffix.map(String::from),
            matches!(keyexpr.body, WireexprOwnedVariant::WireexprLocal(_)),
        )
    }
    match msg {
        NetworkMessage::Push(push) => Some(of(&push.keyexpr)),
        NetworkMessage::Request(request) => Some(of(&request.keyexpr)),
        NetworkMessage::Response(response) => Some(of(&response.keyexpr)),
        NetworkMessage::Declare(declare) => match &declare.body {
            DeclareOwnedVariant::CodecZenohDeclSubscriber(d) => Some(of(&d.keyexpr)),
            DeclareOwnedVariant::CodecZenohDeclQueryable(d) => Some(of(&d.keyexpr)),
            DeclareOwnedVariant::CodecZenohDeclToken(d) => Some(of(&d.keyexpr)),
            _ => None,
        },
        _ => None,
    }
}

// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! Key ids every node of a deployment shares: a dictionary, fixed ahead of time, that numbers key
//! expressions, so a message or a declaration may name its key by the id without a
//! `DeclareKeyExpr` first.
//!
//! # What the dictionary is on the wire
//!
//! zenoh numbers a key expression in the space of whoever declared it, and the `M` bit of a
//! wireexpr says which of a link's two spaces an id is in: set, the sender's; clear, the
//! receiver's. A dictionary every node of the deployment holds is a space both ends of every link
//! share, so an id it holds names the same key whichever bit carries it. A node sends such an id
//! with `M=1`, as it sends an id it declared, and declares nothing; the node that receives it
//! finds the key in its own copy. A stock peer has no copy, which is why every value of the
//! `key-wire-form` policy but `declared` is a deployment's explicit choice.
//!
//! # The rules it states once
//!
//! * An id the dictionary holds names its key in this node's own space too: the node declares
//!   that key under it and no other (`SessionTables::hold_shared_key_ids`), so an `M=0` id the dictionary
//!   holds cannot name anything else, and is read in it on every link, whatever the peer numbers its
//!   own (`LinkKeys::dictionary_read`).
//! * A receiver reads an id in the space its `M` bit names first, as it does without the
//!   dictionary, and one of the peer's space in the dictionary only when that space does not hold it
//!   (`MappingSpaces::with_shared` in `wireexpr_resolve`) and nothing says that the peer may number a
//!   key of its own by it (`LinkKeys::reads_by_ids`), whatever form the link names keys in: the form says
//!   how this node names what it sends. The peer announced the same dictionary in its handshake
//!   (`crate::extkeytable`), or it announced none and has shown since that it holds this one
//!   (`LinkKeys::hear_number`), is one the deployment states by its zid ([`ListHolders`]), or said
//!   nothing against it. What each
//!   peer has shown is one word (`crate::peer_list`), a link's peer's as a group's member's, which the
//!   naming of what is sent and the reading of what comes both ask. A peer of another dictionary, or
//!   that declared a key of its own against this one, numbers keys of its own, and an id it did not
//!   declare names no key; so it is where the link lost something of a silent peer before it named a key
//!   by a number, unless the deployment vouches for it (`LinkKeys::reads_while_whole`), as the
//!   declaration of the number may be what was lost. A peer's own declaration of an id is
//!   read before the dictionary, so a peer that declares as upstream does is read as it always
//!   was, and the two declared spaces are still never read for each other.
//! * What a vouched peer declares outweighs the word given for it: one that declares another key
//!   under an id of the dictionary numbers keys of its own (`LinkKeys::hear_key_declared`), so from
//!   there on no id of its own space is read in the dictionary. The link's log says so once. The dictionary's own key declared under
//!   its id is no such word, nor is any key under an id outside the dictionary, which a node of the
//!   dictionary gives the keys it does not hold.
//! * A vouched peer that names a key by a number of the dictionary it declared no key by, or one the
//!   deployment states by its zid, is named keys as one that announced the dictionary is: by the ids of
//!   it alone, declared none, over any link. It is still told no key outside the dictionary: each goes
//!   whole.
//! * Any other vouched peer is told each entry of the dictionary by a `DeclareKeyExpr` under its id, once on
//!   the link and before the first message that names a key by it (`LinkKeys::owes_entry`): a peer
//!   that holds no dictionary refuses an id it was not declared, and one that holds it is told what
//!   it knows. An entry the link has no room to declare names nothing yet, and the key goes whole.
//! * Under `shared`, over a link that may lose what it carries (`LinkKeys::goes_whole`), no key is
//!   declared to any peer, and every key goes whole but to a peer that holds the dictionary and is
//!   no router: an id whose declaration was lost would name nothing to the peer until the link's end.
//! * How a sender names a key is the `key-wire-form` policy (`key_wire`): `declared` is
//!   upstream's ([`KeyWire::Declared`], the sender does what it does without a dictionary),
//!   `literal` is the whole key, and `shared` is the cheapest of the dictionary's id, an id and
//!   the rest of the key, and the literal (`KeyIds::shared_wire`).
//! * Under `shared` a peer that announced itself a router is sent the declared form: a router
//!   keeps the mappings it was declared, and the dictionary is its peers' and clients'.
//! * A link stated `shared` whose peer announced another dictionary is of the `declared`
//!   form (`LinkKeys::naming`): the peer could not read an id it was not declared. The link's log says
//!   so once.
//! * A key with a wildcard chunk is sent by an id only when the dictionary holds that exact
//!   pattern, and is never cut into an id and a rest: a pattern is matched as a whole by whoever
//!   reads it, and the dictionary numbers the patterns a deployment uses as entries of their own.
//!   Without its exact entry it goes as the literal.
//! * Under `shared` a reply on the key of a query that came by an id of the dictionary mirrors
//!   the query (`reply_key`): the same id and rest, the `M` bit flipped, since the id is in the
//!   requester's space and the requester is the receiver of the reply. A link keeps the key form
//!   of such a query until its `Final` ([`LinkKeys`]); every other reply names its key whole.
//! * The form is the session's, and an endpoint the configuration dials or listens on may be
//!   stated a form of its own ([`LinkKeyForms`]): each link names its keys in the form of the
//!   endpoint it was dialled to or taken on.
//!
//! # What a build carries
//!
//! The module is compiled with the `key-wire-forms` feature: the values of the `key-wire-form`
//! policy that need no dictionary, the form of each link ([`LinkKeys`]) and the endpoints stated a
//! form apart from the session's ([`LinkKeyForms`], [`KeyIdsAtOpen`]). The dictionary, the
//! `shared` form that names a key by it and the replies that mirror a query's id are the
//! `shared-key-ids` feature's, which turns `key-wire-forms` on: a build with the forms alone
//! refuses `shared` at the open as a session given no dictionary is refused, and refuses a
//! document's `zext/key-ids/dictionary` by name.
//!
//! # Where it lives
//!
//! The dictionary is data an open is handed ([`KeyIdsAtOpen`]), held on the heap and shared by
//! every link of the session (`KeyIds`); the session's `MAX_SHARED_KEY_IDS`
//! ([`crate::limits::SessionLimits`]) bounds how many entries an open may hand it
//! (`KeyIdsAtOpen::check_limits`). An image with no allocator has no dictionary yet.
//!
//! A configuration document states it as `zext/key-ids`, read with the rest of the document's
//! `zext` member (`crate::policy_document`), whose refusals it shares
//! ([`crate::policy_document::KeyIdsReason`]). What an open's caller states beside the document is
//! composed over it ([`KeyIdsAtOpen::over`]), as the policies are. The document alone states the
//! nodes that hold the dictionary and say none of it ([`ListHolders`]).

use alloc::string::String;
use alloc::vec::Vec;
#[cfg(feature = "shared-key-ids")]
use core::cmp::Ordering;
use core::fmt;
#[cfg(feature = "shared-key-ids")]
use core::mem::size_of;
#[cfg(feature = "group-key-form")]
use core::ptr::NonNull;
#[cfg(feature = "group-key-form")]
use wz_heap::Block;
#[cfg(feature = "group-key-form")]
use wz_own::{CountLayout, DynCount, Owed};

use crate::bounded::{heap_text_copy, push_heap_row};
#[cfg(feature = "shared-key-ids")]
use crate::caps;
#[cfg(feature = "shared-key-ids")]
use crate::json5::number_as_u64;
use crate::json5::Json5Value;
#[cfg(feature = "shared-key-ids")]
use crate::json5_lex::Json5Str;
use crate::json5_lex::Lexer;
#[cfg(feature = "shared-key-ids")]
use crate::json5_rows::{after_element, read_more_rows, Row};
use crate::json5_rows::{
    after_member, first, open_object, read_rows, Refused, RowMember, RowValue,
};
use crate::keyexpr_canon::KeyexprRefusal;
#[cfg(feature = "shared-key-ids")]
use crate::keyexpr_canon::{is_canon, validate_keyexpr};
#[cfg(feature = "shared-key-ids")]
use crate::keyexpr_match::is_wild;
#[cfg(feature = "shared-key-ids")]
use crate::limit_binding::Quota;
#[cfg(feature = "shared-key-ids")]
use crate::limits::SessionLimits;
use crate::link::HeapRefused;
#[cfg(feature = "shared-key-ids")]
use crate::peer_list::{Evidence, PeerList, PeerWord, Said, Shown};
use crate::policy::{GroupKeyForm, KeyWireForm, SessionPolicy};
use crate::policy_binding::PolicyValue;
use crate::policy_document::{KeyIdsReason, Origin, Reason, Refusal, Refusals};
use crate::transport_refusal::EndpointAt;
use crate::wire_id::ExprId;

#[cfg(feature = "shared-key-ids")]
mod block;
#[cfg(all(feature = "shared-key-ids", feature = "process-runtime"))]
use block::live;
#[cfg(feature = "shared-key-ids")]
pub use block::{BlockDoor, DoorAsk, BLOCK_ALIGN, PLACE_BYTES};
#[cfg(feature = "shared-key-ids")]
use block::{IdsBlock, Making};

/// Where the block of a dictionary is taken: nowhere, in a build that reads none.
#[cfg(not(feature = "shared-key-ids"))]
#[derive(Clone, Copy)]
pub enum BlockDoor {}

/// The nodes a deployment states, by zid, to hold the session's dictionary though they say none of
/// it: one that only listens never shows it (`crate::peer_list`). It is the statement of a node, not a
/// proof: what the node declares or announces against it stands. None is kept by a build without
/// `group-key-form`.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ListHolders {
    /// The zids, each its sixteen bytes as one little-endian number: `None` for no node.
    #[cfg(feature = "group-key-form")]
    zids: Option<Zids>,
}

/// The zids of [`ListHolders`], one list for each of its holders.
// Not an `Arc`, whose making ends the program where the heap refuses it.
#[cfg(feature = "group-key-form")]
#[derive(Clone)]
struct Zids(Owed<HeldZids>);

#[cfg(feature = "group-key-form")]
#[repr(C)]
struct HeldZids {
    holders: DynCount,
    zids: Vec<u128>,
}

// SAFETY: the count is the first field of the value, which the last run of it gives back.
#[cfg(feature = "group-key-form")]
unsafe impl CountLayout for HeldZids {
    type Target = Self;

    fn count(at: NonNull<Self>) -> NonNull<DynCount> {
        at.cast()
    }
}

#[cfg(feature = "group-key-form")]
impl Zids {
    /// `zids` with one holder, or the refusal of a heap with no room for the holding.
    fn of(zids: Vec<u128>) -> Result<Self, HeapRefused> {
        /// # Safety
        /// `count` is that of a [`HeldZids`] of [`Zids::of`], with no holder left.
        unsafe fn let_go(count: NonNull<DynCount>) {
            // SAFETY: the caller's: `Block::into_raw` answered the place, given back once.
            drop(unsafe { Block::from_raw(count.cast::<HeldZids>()) });
        }
        let held = Block::try_new(HeldZids {
            holders: DynCount::new(let_go),
            zids,
        })
        .map_err(|_| HeapRefused)?;
        // SAFETY: the value was made with a count of one, which this takes over.
        Ok(Self(unsafe { Owed::from_raw(Block::into_raw(held)) }))
    }

    fn as_slice(&self) -> &[u128] {
        // SAFETY: this holder's count keeps the value, which no one writes once it is made.
        unsafe { &self.0.at().as_ref().zids }
    }
}

#[cfg(feature = "group-key-form")]
impl fmt::Debug for Zids {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.as_slice().fmt(f)
    }
}

#[cfg(feature = "group-key-form")]
impl PartialEq for Zids {
    fn eq(&self, other: &Self) -> bool {
        self.as_slice() == other.as_slice()
    }
}

#[cfg(feature = "group-key-form")]
impl Eq for Zids {}

impl ListHolders {
    /// No node.
    pub const NONE: Self = Self {
        #[cfg(feature = "group-key-form")]
        zids: None,
    };
}

#[cfg(feature = "group-key-form")]
impl ListHolders {
    /// The nodes of `zids`, each the sixteen bytes of a zid as one little-endian number. What an open
    /// refuses of them is `KeyIdsAtOpen::check_under`'s to say.
    pub fn new(zids: Vec<u128>) -> Result<Self, HeapRefused> {
        Ok(Self {
            zids: match zids.is_empty() {
                true => None,
                false => Some(Zids::of(zids)?),
            },
        })
    }

    /// The zid `text` spells as `z_id_to_string` writes one: at most 32 lowercase hexadecimal
    /// digits, the last byte of the zid first. zenoh-pico writes the leading zeros and zenoh does not,
    /// and either is read. `None` for any other text.
    fn zid_of(text: &str) -> Option<u128> {
        const DIGITS: usize = 2 * core::mem::size_of::<u128>();
        let digits = Some(text).filter(|text| text.len() <= DIGITS);
        crate::credential_identity::lowercase_hex(digits?)
    }

    /// The nodes, each the sixteen bytes of its zid as one little-endian number, in the order they
    /// were stated.
    pub fn zids(&self) -> &[u128] {
        self.zids.as_ref().map_or(&[], |zids| zids.as_slice())
    }

    /// Whether none is stated.
    pub fn is_empty(&self) -> bool {
        self.zids.is_none()
    }

    /// Whether the node of `zid` is one of them.
    pub fn has(&self, zid: &crate::session_zid::SessionZid) -> bool {
        self.zids.as_ref().is_some_and(|zids| {
            zids.as_slice()
                .contains(&u128::from_le_bytes(zid.to_padded()))
        })
    }

    /// Whether a session may be opened with them: no more than a group has members, each a node's zid
    /// and each stated once.
    fn check(&self) -> Result<(), KeyIdsRefused> {
        let zids = self.zids.as_ref().map_or(&[][..], |zids| zids.as_slice());
        if zids.len() > caps::MAX_GROUP_MEMBERS {
            return Err(KeyIdsRefused::TooManyHolders {
                stated: zids.len(),
                limit: caps::MAX_GROUP_MEMBERS,
            });
        }
        for (at, zid) in zids.iter().enumerate() {
            if *zid == 0 {
                return Err(KeyIdsRefused::HolderOfZeroZid { at });
            }
            if zids.iter().take(at).any(|before| before == zid) {
                return Err(KeyIdsRefused::HolderStatedTwice { at });
            }
        }
        Ok(())
    }
}

/// Why a dictionary, or a form that needs one, was refused.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum KeyIdsRefused {
    /// More entries than the session's `MAX_SHARED_KEY_IDS` admits.
    TooMany {
        /// How many entries were given.
        stated: usize,
        /// How many the session's limit admits.
        limit: usize,
    },
    /// The entry at `at`, counted from 0 in the order given, names id 0, which is the literal's.
    ZeroId {
        /// The entry's place in the order given.
        at: usize,
    },
    /// The entry at `at` names a key longer than a message can state: `u16::MAX` bytes.
    KeyTooLong {
        /// The entry's place in the order given.
        at: usize,
        /// How many bytes the key is.
        bytes: usize,
    },
    /// Two entries name the same id.
    DuplicateId {
        /// The id named twice.
        id: ExprId,
    },
    /// Two entries name the same key.
    DuplicateKey {
        /// The key named twice.
        key: String,
    },
    /// The entry at `at` names a text that is not a canonical key expression.
    NotAKeyExpr {
        /// The entry's place in the order given.
        at: usize,
        /// Where and why the text stops being one.
        refusal: KeyexprRefusal,
    },
    /// No memory was given for the dictionary.
    NoRoom,
    /// The form is `shared`, for the session or for a link, and no dictionary was given.
    SharedWithoutDictionary,
    /// Two link statements name the same locator.
    DuplicateLink {
        /// The locator named twice.
        locator: String,
    },
    /// `liveliness-interest-keyexprs` is `omit` and the session, or a link of it, does not name
    /// keys by the dictionary (`shared`), where the engine that opens it keeps `omit` to such
    /// sessions (the faces of the zenoh-c ABI, `LivelinessInterestKeyexprs::admitted`).
    KeyexprsOmittedUnshared,
    /// The form is `on-use`, for the session or for a link, which the build does not carry
    /// (`keyexpr-declare-on-use`) or the engine that opens the session does not do.
    OnUseNotCarried,
    /// The policy `group-key-form` is `shared` and no dictionary was given.
    GroupsWithoutDictionary,
    /// More nodes are stated to hold the dictionary than a group has members.
    #[cfg(feature = "group-key-form")]
    TooManyHolders {
        /// How many were stated.
        stated: usize,
        /// `MAX_GROUP_MEMBERS`.
        limit: usize,
    },
    /// The node stated at `at`, counted from 0, to hold the dictionary is of zid 0, which no node
    /// has.
    #[cfg(feature = "group-key-form")]
    HolderOfZeroZid {
        /// The node's place in the order given.
        at: usize,
    },
    /// The node stated at `at` to hold the dictionary was stated before.
    #[cfg(feature = "group-key-form")]
    HolderStatedTwice {
        /// The second statement's place in the order given.
        at: usize,
    },
}

impl fmt::Display for KeyIdsRefused {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::TooMany { stated, limit } => write!(
                f,
                "the key-id dictionary has {stated} entries and the session's limit is {limit} \
                 (MAX_SHARED_KEY_IDS)"
            ),
            Self::ZeroId { at } => write!(
                f,
                "entry {at} of the key-id dictionary names id 0, which no key may have"
            ),
            Self::KeyTooLong { at, bytes } => write!(
                f,
                "entry {at} of the key-id dictionary names a key of {bytes} bytes, more than the \
                 {} a message can state",
                u16::MAX
            ),
            Self::DuplicateId { id } => {
                write!(f, "the key-id dictionary names id {id} twice")
            }
            Self::DuplicateKey { key } => {
                write!(f, "the key-id dictionary names the key {key:?} twice")
            }
            Self::NotAKeyExpr { at, refusal } => write!(
                f,
                "entry {at} of the key-id dictionary is not a canonical key expression \
                 ({:?} at byte {})",
                refusal.fault, refusal.offset
            ),
            Self::NoRoom => f.write_str("no memory was given for the key-id dictionary"),
            Self::SharedWithoutDictionary => f.write_str(
                "the key-wire form is `shared` and the session was given no key-id dictionary",
            ),
            Self::DuplicateLink { locator } => write!(
                f,
                "the key-wire form of the link {locator:?} is stated twice"
            ),
            Self::KeyexprsOmittedUnshared => f.write_str(
                "liveliness-interest-keyexprs is `omit` and a link of the session does not name \
                 keys by the key-id dictionary (key-wire-form `shared`)",
            ),
            Self::OnUseNotCarried => f.write_str(
                "the key-wire form is `on-use`, which this build does not carry \
                 (keyexpr-declare-on-use)",
            ),
            Self::GroupsWithoutDictionary => f.write_str(
                "the policy group-key-form is `shared` and the session was given no key-id \
                 dictionary",
            ),
            #[cfg(feature = "group-key-form")]
            Self::TooManyHolders { stated, limit } => write!(
                f,
                "{stated} nodes are stated to hold the key-id dictionary and a group has at most \
                 {limit} members (MAX_GROUP_MEMBERS)"
            ),
            #[cfg(feature = "group-key-form")]
            Self::HolderOfZeroZid { at } => write!(
                f,
                "entry {at} of the nodes stated to hold the key-id dictionary is zid 0, which no \
                 node has"
            ),
            #[cfg(feature = "group-key-form")]
            Self::HolderStatedTwice { at } => write!(
                f,
                "entry {at} of the nodes stated to hold the key-id dictionary was stated before"
            ),
        }
    }
}

impl core::error::Error for KeyIdsRefused {}

/// One fault of a dictionary's entries, borrowed from them: the rules of a dictionary stated once,
/// for [`KeyIds::new`], which refuses the first, and for the reader of a document's
/// `zext/key-ids`, which reports each ([`read_document_member`]). How many entries a session may
/// hold is not a rule of the entries but of the session's limits ([`KeyIds::within`]).
#[cfg(feature = "shared-key-ids")]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Fault<'a> {
    ZeroId {
        at: usize,
    },
    KeyTooLong {
        at: usize,
        bytes: usize,
    },
    NotAKeyExpr {
        at: usize,
        key: &'a str,
        refusal: KeyexprRefusal,
    },
    DuplicateId {
        id: ExprId,
    },
    DuplicateKey {
        key: &'a str,
    },
}

#[cfg(feature = "shared-key-ids")]
impl<'a> Fault<'a> {
    /// The fault as an open's door refuses it.
    fn refused(self) -> KeyIdsRefused {
        match self {
            Self::ZeroId { at } => KeyIdsRefused::ZeroId { at },
            Self::KeyTooLong { at, bytes } => KeyIdsRefused::KeyTooLong { at, bytes },
            Self::NotAKeyExpr { at, refusal, .. } => KeyIdsRefused::NotAKeyExpr { at, refusal },
            Self::DuplicateId { id } => KeyIdsRefused::DuplicateId { id },
            Self::DuplicateKey { key } => KeyIdsRefused::DuplicateKey {
                key: match heap_text_copy(key) {
                    Some(key) => key,
                    None => return KeyIdsRefused::NoRoom,
                },
            },
        }
    }

    /// The fault as a document's reader reports it.
    fn reason(self) -> KeyIdsReason<'a> {
        match self {
            Self::ZeroId { at } => KeyIdsReason::ZeroId { at },
            Self::KeyTooLong { at, bytes } => KeyIdsReason::KeyTooLong { at, bytes },
            Self::NotAKeyExpr { at, key, refusal } => {
                KeyIdsReason::NotAKeyExpr { at, key, refusal }
            }
            Self::DuplicateId { id } => KeyIdsReason::DuplicateId { id },
            Self::DuplicateKey { key } => KeyIdsReason::DuplicateKey { key },
        }
    }
}

/// Each fault of the entries of a dictionary, those read whole, each with its place among them,
/// its id and its key: each entry's own faults in their order (id 0, a key longer than a message can
/// state, then one that is not a canonical key expression), then each id and each key named more than once, ascending, once
/// each. An id 0 named twice is refused as id 0 and not again as a duplicate. Refused where the heap
/// had no room to order the ids and keys in, the entries' own faults reported.
#[cfg(feature = "shared-key-ids")]
pub(crate) fn dictionary_faults<'a>(
    entries: &[(usize, ExprId, &'a str)],
    mut report: impl FnMut(Fault<'a>),
) -> Result<(), HeapRefused> {
    for &(at, id, key) in entries {
        if id == 0 {
            report(Fault::ZeroId { at });
        }
        if u16::try_from(key.len()).is_err() {
            report(Fault::KeyTooLong {
                at,
                bytes: key.len(),
            });
        }
        if let Err(refusal) = validate_keyexpr(key) {
            report(Fault::NotAKeyExpr { at, key, refusal });
        }
    }
    let (mut ids, mut ids_again) = (Vec::new(), Vec::new());
    let (mut keys, mut keys_again) = (Vec::new(), Vec::new());
    for &(_, id, key) in entries {
        if id != 0 && !placed(&mut ids, id)? {
            placed(&mut ids_again, id)?;
        }
        if !placed(&mut keys, key)? {
            placed(&mut keys_again, key)?;
        }
    }
    for id in ids_again {
        report(Fault::DuplicateId { id });
    }
    for key in keys_again {
        report(Fault::DuplicateKey { key });
    }
    for &(_, id, key) in entries {
        for fault in against_the_build(id, key).into_iter().flatten() {
            report(fault);
        }
    }
    Ok(())
}

/// The faults an entry has against the build's key table, which is read beside the dictionary on a
/// link whose peer holds it too (`crate::extkeytable`), so an entry is checked against it as
/// against another entry: the table's own entry again is no fault, and one that names a listed id
/// under another key, or a listed key under another id, would give one wire name two meanings on
/// such a link.
#[cfg(feature = "shared-key-ids")]
fn against_the_build<'a>(id: ExprId, key: &'a str) -> [Option<Fault<'a>>; 2] {
    #[cfg(feature = "static-key-ids")]
    {
        let built = &crate::static_key_ids::BUILT;
        [
            built
                .key_of(id)
                .filter(|listed| *listed != key)
                .map(|_| Fault::DuplicateId { id }),
            built
                .id_of(key)
                .filter(|listed| *listed != id)
                .map(|_| Fault::DuplicateKey { key }),
        ]
    }
    #[cfg(not(feature = "static-key-ids"))]
    {
        let _ = (id, key);
        [None, None]
    }
}

/// Put `value` at its place in `list`, which ascends; `false` where the list holds it already.
#[cfg(feature = "shared-key-ids")]
fn placed<T: Ord>(list: &mut Vec<T>, value: T) -> Result<bool, HeapRefused> {
    let Err(at) = list.binary_search(&value) else {
        return Ok(false);
    };
    list.try_reserve(1).map_err(|_| HeapRefused)?;
    list.insert(at, value);
    Ok(true)
}

/// One entry: an id, and where the key it names lies in the dictionary's text.
#[cfg(feature = "shared-key-ids")]
#[derive(Debug, Clone, Copy)]
struct Entry {
    /// Where the key begins, in bytes of the text.
    at: u32,
    /// How many bytes the key is: a message states a key's length in no more.
    len: u16,
    id: ExprId,
    /// How many bytes past its key the entry ends in the text, where the text holds a document's
    /// list; 0 where it is the keys alone.
    tail: u16,
    /// No fact of this entry: the place of the entry whose key is, in the order of [`key_rank`],
    /// the one after as many keys as there are entries before this one.
    by_key: u16,
}

#[cfg(feature = "shared-key-ids")]
impl Entry {
    /// The entry's key, in the `text` it was placed for.
    fn key<'t>(&self, text: &'t str) -> &'t str {
        text.get(self.at as usize..self.key_end())
            .unwrap_or_default()
    }

    fn key_end(&self) -> usize {
        (self.at as usize).saturating_add(usize::from(self.len))
    }

    /// Where the entry ends in a document's list.
    fn end(&self) -> usize {
        self.key_end().saturating_add(usize::from(self.tail))
    }
}

/// What a list may take beside its keys, for each entry, and still be kept as the dictionary's
/// text: what an entry whose key is a block of its own takes, the block's header and its place in
/// the order by key counted, past what one takes here. A list written wider than that is kept as
/// its keys alone, but for one that lies in a place it does not fill, so knowing a list again never
/// costs a session memory. The whole document is kept only in such a place.
#[cfg(feature = "shared-key-ids")]
const BESIDE_A_KEY: usize =
    (size_of::<(ExprId, String)>() + 2 * size_of::<usize>()).saturating_sub(size_of::<Entry>());

/// The dictionary: key expressions numbered ahead of time, the same on every node of a deployment.
///
/// Built once and read only, each clone another holder of the one. Both reads are binary searches:
/// an id to its key (what a receiver asks) and a key to its id (what a sender asks). Its keys lie
/// in one text, which for a dictionary a document states is the document, or the list as it writes
/// it: the same list handed to another open is known by its bytes and not read again
/// ([`read_member_in`]), and the same document by its own ([`Self::is_of`]).
#[cfg(feature = "shared-key-ids")]
#[derive(Debug, Clone)]
pub struct KeyIds(
    /// The entries, ascending by id, and the text: the document its list lies in, that list from its
    /// `[` to its `]`, or the keys alone, one after another.
    IdsBlock,
);

/// How wide a text that holds more than the keys of `entries` may be and still be kept
/// ([`BESIDE_A_KEY`]).
#[cfg(feature = "shared-key-ids")]
fn widest(entries: &[Entry]) -> usize {
    entries
        .iter()
        .fold(entries.len().saturating_mul(BESIDE_A_KEY), |sum, entry| {
            sum.saturating_add(usize::from(entry.len))
        })
}

/// Two dictionaries are equal when they name the same keys by the same ids, whatever text they were
/// read from.
#[cfg(feature = "shared-key-ids")]
impl PartialEq for KeyIds {
    fn eq(&self, other: &Self) -> bool {
        self.len() == other.len() && self.iter().eq(other.iter())
    }
}

#[cfg(feature = "shared-key-ids")]
impl Eq for KeyIds {}

/// The rank of the entry whose key is `key` among the entries by key, or the rank it belongs at.
/// The keys are in the order of their lengths, those of one length in the order of their bytes: an
/// entry's length lies in its row, so its text is read only where the lengths are one.
#[cfg(feature = "shared-key-ids")]
fn key_rank(text: &str, entries: &[Entry], key: &str) -> Result<usize, usize> {
    let key = key.as_bytes();
    entries.binary_search_by(|ranked| {
        let Some(entry) = entries.get(usize::from(ranked.by_key)) else {
            return Ordering::Less;
        };
        let len = usize::from(entry.len).cmp(&key.len());
        len.then_with(|| {
            let held = text.as_bytes().get(entry.at as usize..entry.key_end());
            held.unwrap_or_default().cmp(key)
        })
    })
}

/// A dictionary being made, each entry put at its place in both orders as it is read.
#[cfg(feature = "shared-key-ids")]
struct Placing<'a> {
    /// The document, while the entries placed lie in it; past it they lie in the block's own text.
    document: Option<&'a str>,
    /// Where the document's list begins.
    from: usize,
    door: Option<BlockDoor>,
    /// What is placed so far; none before the first entry.
    ids: Option<Making>,
    /// Whether an entry was refused as the block had no room for it, not for a fault of its own.
    no_room: bool,
}

#[cfg(feature = "shared-key-ids")]
impl<'a> Placing<'a> {
    /// Of the list `document` has at `from`, its block taken at `door`.
    fn new(document: &'a str, from: usize, door: Option<BlockDoor>) -> Self {
        Self {
            document: Some(document),
            from,
            door,
            ids: None,
            no_room: false,
        }
    }

    /// The block, taken where none is yet, for as many entries as the text ahead has of the first,
    /// which ends at `end`: of no more than a session is let hold where its program states no
    /// limit, so a longer list, or a text that only seems to be one, takes more as it is read.
    fn block(&mut self, end: usize) -> Option<&mut Making> {
        if self.ids.is_none() {
            let document = self.document.map_or(0, str::len);
            let ahead = document.saturating_sub(self.from);
            let end = end.saturating_sub(self.from);
            let entries = ahead
                .checked_div(end)
                .map_or(1, |more| more.saturating_add(1))
                .min(caps::MAX_SHARED_KEY_IDS);
            let text = ahead.min(entries.saturating_mul(end));
            self.ids = Making::taken(self.door, entries, text);
            self.no_room |= self.ids.is_none();
        }
        self.ids.as_mut()
    }

    /// Put `entry`, whose key lies in the text, at its place. `None` for an entry with a fault:
    /// [`dictionary_faults`] names it.
    fn place(&mut self, entry: Entry) -> Option<()> {
        let ids = self.ids.as_mut()?;
        let entries = ids.rows();
        let text = self.document.unwrap_or(ids.text());
        let key = entry.key(text);
        if entry.id == 0
            || !is_canon(key)
            || against_the_build(entry.id, key).iter().any(Option::is_some)
        {
            return None;
        }
        let rank = key_rank(text, entries, key).err()?;
        let count = entries.len();
        let at = match entries.last() {
            // A list written in the order of its ids asks one comparison an entry.
            Some(last) if last.id >= entry.id => entries
                .binary_search_by_key(&entry.id, |placed| placed.id)
                .err()?,
            _ => count,
        };
        if at < count {
            for ranked in ids.rows_mut() {
                if usize::from(ranked.by_key) >= at {
                    ranked.by_key = ranked.by_key.checked_add(1)?;
                }
            }
        }
        if ids.insert(at, entry).is_none() {
            self.no_room = true;
            return None;
        }
        let entries = ids.rows_mut();
        // The order by key is no fact of the entries it lies in, so what of it the entries past
        // this one took along goes back, and what comes after this one's rank a place further.
        if at < count {
            let mut carried = 0;
            for ranked in entries.get_mut(at..)?.iter_mut().rev() {
                core::mem::swap(&mut ranked.by_key, &mut carried);
            }
        }
        let mut carried = u16::try_from(at).ok()?;
        for ranked in entries.get_mut(rank..)? {
            core::mem::swap(&mut ranked.by_key, &mut carried);
        }
        Some(())
    }

    /// [`Self::place`] of the entry of the list that ends at `end` and names `key`, both counted
    /// from the document's start.
    fn place_written(
        &mut self,
        id: ExprId,
        key: Json5Str<'_>,
        at: usize,
        end: usize,
    ) -> Option<()> {
        self.block(end)?;
        if self.document.is_some() {
            if let Some(entry) = key.plain().and_then(|key| {
                Some(Entry {
                    at: u32::try_from(at).ok()?,
                    len: u16::try_from(key.len()).ok()?,
                    id,
                    tail: u16::try_from(end.checked_sub(at)?.checked_sub(key.len())?).ok()?,
                    by_key: 0,
                })
            }) {
                return self.place(entry);
            }
            // A key written with an escape lies nowhere in the document.
            self.keep_keys_alone()?;
        }
        self.place_key(id, |text| key.decode_into(text).is_ok())
    }

    /// [`Self::place`] of an entry whose key `write` puts at the end of the block's text.
    fn place_key(&mut self, id: ExprId, write: impl FnOnce(&mut Making) -> bool) -> Option<()> {
        let ids = self.ids.as_mut()?;
        let at = ids.text().len();
        if !write(ids) {
            self.no_room = true;
            return None;
        }
        let len = ids.text().len().checked_sub(at)?;
        self.place(Entry {
            at: u32::try_from(at).ok()?,
            len: u16::try_from(len).ok()?,
            id,
            tail: 0,
            by_key: 0,
        })
    }

    /// Place the entries of `live` its list and this one state alike up to their first difference,
    /// and answer where in the document they end: where the reading goes on.
    fn place_alike(&mut self, live: &KeyIds) -> Option<usize> {
        let ahead = self.document?.get(self.from..)?;
        let list = live.0.list()?;
        let (from, to) = (
            u32::try_from(list.start).ok()?,
            u32::try_from(self.from).ok()?,
        );
        let alike = live
            .0
            .text()
            .get(list)?
            .bytes()
            .zip(ahead.bytes())
            .take_while(|(live, stated)| live == stated)
            .count();
        let alike = self.from.checked_add(alike)?;
        let mut end = None;
        for entry in live.entries() {
            let entry = Entry {
                at: entry.at.checked_sub(from)?.checked_add(to)?,
                ..*entry
            };
            if entry.end() <= alike {
                self.block(entry.end())?;
                self.place(entry)?;
                end = end.max(Some(entry.end()));
            }
        }
        end
    }

    /// Copy the keys out of the document into a text of theirs.
    fn keep_keys_alone(&mut self) -> Option<()> {
        let Some(document) = self.document.take() else {
            return Some(());
        };
        let ids = self.ids.as_mut()?;
        for place in 0..ids.rows().len() {
            let at = u32::try_from(ids.text().len()).ok()?;
            let entry = ids.rows().get(place).copied()?;
            if ids.push_text(entry.key(document)).is_none() {
                self.no_room = true;
                return None;
            }
            let kept = ids.rows_mut().get_mut(place)?;
            kept.at = at;
            kept.tail = 0;
        }
        Some(())
    }

    /// The dictionary, its list the document's to `end`; `None` where no entry was placed. Its text
    /// is written once: the document where it lies in a place that holds it, as the entries were
    /// placed in it, or else the list.
    fn made(mut self, end: usize) -> Option<KeyIds> {
        let ids = self.ids.as_mut()?;
        let read = self
            .document
            .and_then(|document| Some((document, document.get(self.from..end)?)));
        match read {
            Some((document, _)) if document.len() <= ids.place_for_text() => {
                ids.hold(document, self.from..end)?;
            }
            Some((_, list)) if list.len() <= widest(ids.rows()).max(ids.place_for_text()) => {
                let from = u32::try_from(self.from).ok()?;
                for row in ids.rows_mut() {
                    row.at = row.at.checked_sub(from)?;
                }
                ids.hold(list, 0..list.len())?;
            }
            _ => self.keep_keys_alone()?,
        }
        self.ids.map(|ids| KeyIds(ids.fitted()))
    }
}

#[cfg(feature = "shared-key-ids")]
impl KeyIds {
    /// The dictionary of `entries`, each an id and the key it names. Refused when an id is 0 or
    /// named twice, when a key is named twice, and when a key is not a canonical key expression or is
    /// longer than a message can state;
    /// the order the entries are given in does not matter. How many entries a session may be
    /// handed is its limits', judged when the dictionary is handed over ([`Self::within`]).
    pub fn new<'a>(
        entries: impl IntoIterator<Item = (ExprId, &'a str)>,
    ) -> Result<Self, KeyIdsRefused> {
        let entries = entries.into_iter();
        let mut given: Vec<(usize, ExprId, &'a str)> = Vec::new();
        given
            .try_reserve_exact(entries.size_hint().0)
            .map_err(|_| KeyIdsRefused::NoRoom)?;
        for (at, (id, key)) in entries.enumerate() {
            given.try_reserve(1).map_err(|_| KeyIdsRefused::NoRoom)?;
            given.push((at, id, key));
        }
        Self::of_given(&given).ok_or_else(|| Self::refusal_of(&given))
    }

    /// Why no dictionary is made of `given`: its first fault, or the heap's. Not generic, as
    /// [`Self::of_given`] is not.
    #[cold]
    fn refusal_of(given: &[(usize, ExprId, &str)]) -> KeyIdsRefused {
        let mut first = None;
        // A heap that fails the reading of the faults is the refusal where none was found before.
        let _ = dictionary_faults(given, |fault| {
            first.get_or_insert(fault);
        });
        first.map_or(KeyIdsRefused::NoRoom, Fault::refused)
    }

    /// The dictionary of `given`, each with its place, or `None` for entries with a fault. Not
    /// generic, so it is compiled once however many kinds of source a build hands [`Self::new`].
    fn of_given(given: &[(usize, ExprId, &str)]) -> Option<Self> {
        let text = given
            .iter()
            .fold(0usize, |sum, (_, _, key)| sum.saturating_add(key.len()));
        let mut placing = Placing {
            document: None,
            from: 0,
            door: None,
            ids: Some(Making::taken(None, given.len(), text)?),
            no_room: false,
        };
        for &(_, id, key) in given {
            placing.place_key(id, |ids| ids.push_text(key).is_some())?;
        }
        placing.made(0)
    }

    /// The entries, ascending by id.
    fn entries(&self) -> &[Entry] {
        self.0.rows()
    }

    /// The list the dictionary was read from, where it keeps it.
    fn list(&self) -> Option<&str> {
        self.0.text().get(self.0.list()?)
    }

    /// The dictionary the process last named ([`Self::named`]), while a session or a config holds it.
    #[cfg(feature = "process-runtime")]
    pub fn live() -> Option<Self> {
        live::held().map(Self)
    }

    /// Whether `document` is the one this dictionary was read from and named with: false for any
    /// other, one that states the same list among them.
    #[cfg(feature = "process-runtime")]
    pub fn is_of(&self, document: &[u8]) -> bool {
        self.0
            .document()
            .is_some_and(|kept| kept.as_bytes() == document)
    }

    /// This dictionary, just read of a document, for the next reading of the process to find
    /// ([`Self::live`]): known by its list, and by its document ([`Self::is_of`]) where the
    /// document lies whole in the block with room for `beside`, what its reader is to know of the
    /// rest of it. One another holder reads or the process named before is left as it is.
    #[cfg(feature = "process-runtime")]
    #[must_use]
    pub fn named<T: Copy + Send + Sync + 'static>(
        self,
        beside: Option<(&T, impl Iterator<Item = usize>)>,
    ) -> Self {
        match Making::again(self.0) {
            Ok(mut block) => {
                if let Some((value, numbers)) = beside {
                    block.keep_beside(value, numbers);
                }
                Self(block.named())
            }
            Err(block) => Self(block),
        }
    }

    /// What the reader of the document this dictionary was named with had kept beside it
    /// ([`Self::named`]): `None` where nothing was, or a value of another type.
    #[cfg(feature = "process-runtime")]
    pub fn beside<T: Copy + Send + Sync + 'static>(
        &self,
    ) -> Option<(T, impl Iterator<Item = usize> + '_)> {
        self.0.beside()
    }

    /// Whether `other` is this dictionary, and not only one of the same entries.
    pub fn is(&self, other: &Self) -> bool {
        self.0.is(&other.0)
    }

    /// Whether a session whose `MAX_SHARED_KEY_IDS` is `quota` may hold the dictionary: refused
    /// as [`KeyIdsRefused::TooMany`] when it has more entries than the quota admits.
    pub fn within(&self, quota: Quota) -> Result<(), KeyIdsRefused> {
        if quota.admits(self.len()) {
            return Ok(());
        }
        Err(KeyIdsRefused::TooMany {
            stated: self.len(),
            // A quota that refuses a count has a bound.
            limit: quota.most().unwrap_or(usize::MAX),
        })
    }

    /// Each entry, its id and its key, ascending by id.
    pub fn iter(&self) -> impl Iterator<Item = (ExprId, &str)> + '_ {
        self.entries()
            .iter()
            .map(|entry| (entry.id, entry.key(self.0.text())))
    }

    /// What a node announces of the dictionary in its handshake (`crate::extkeytable`), `None` for
    /// the one of no entry, which names nothing: the same for two dictionaries of the same entries,
    /// whatever text they were read from.
    pub fn digest(&self) -> Option<u64> {
        self.iter()
            .fold(
                crate::text_hash::KeyListDigest::EMPTY,
                |digest, (id, key)| digest.and(id, key),
            )
            .announced()
    }

    /// How many entries the dictionary holds.
    pub fn len(&self) -> usize {
        self.entries().len()
    }

    /// Whether the dictionary holds no entry.
    pub fn is_empty(&self) -> bool {
        self.entries().is_empty()
    }

    /// The place of the entry of `id` among the entries, ascending by id: the same for as long as
    /// anyone holds the dictionary, so one who keeps it reads the entry with no search
    /// ([`Self::entry_at`]). Never `u16::MAX`: an id is one of 65,535, and no two entries have one.
    pub fn place_of(&self, id: ExprId) -> Option<u16> {
        let at = self
            .entries()
            .binary_search_by_key(&id, |entry| entry.id)
            .ok()?;
        // An id each, so no more entries than ids.
        u16::try_from(at).ok()
    }

    /// The entry at the place `at`, its id and its key; `None` past the last.
    pub fn entry_at(&self, at: u16) -> Option<(ExprId, &str)> {
        let entry = self.entries().get(usize::from(at))?;
        Some((entry.id, entry.key(self.0.text())))
    }

    /// Whether `id` declared as `key` contradicts the dictionary, which names another key by it: a
    /// node of the dictionary declares no key so, and gives the keys outside it ids outside it.
    pub fn names_another(&self, id: ExprId, key: &str) -> bool {
        self.key_of(id).is_some_and(|named| named != key)
    }

    /// The key `id` names, or `None` when the dictionary does not hold it.
    pub fn key_of(&self, id: ExprId) -> Option<&str> {
        self.entry_at(self.place_of(id)?).map(|(_, key)| key)
    }

    /// The id of `key`, or `None` when the dictionary does not hold it. The key is compared as it
    /// is written: a key is in the dictionary when its text is.
    pub fn id_of(&self, key: &str) -> Option<ExprId> {
        let entries = self.entries();
        key_rank(self.0.text(), entries, key)
            .ok()
            .and_then(|rank| entries.get(rank))
            .and_then(|ranked| entries.get(usize::from(ranked.by_key)))
            .map(|entry| entry.id)
    }

    /// Whether `id` is one of the dictionary's, and so not one this node may declare another key
    /// expression under.
    pub fn reserves(&self, id: ExprId) -> bool {
        self.key_of(id).is_some()
    }

    /// The first id from `from` on that the dictionary does not hold: the id a node that holds
    /// the dictionary declares its next key expression under. `None` when `from` is 0 (a spent
    /// counter) or every id from it on is the dictionary's.
    pub fn next_free_id(&self, from: ExprId) -> Option<ExprId> {
        if from == 0 {
            return None;
        }
        let at = self.entries().partition_point(|entry| entry.id < from);
        // The entries from there on ascend, so the ids held in a row from `from` lie in a row too.
        let mut id = from;
        for entry in self.entries().get(at..).unwrap_or_default() {
            if entry.id != id {
                break;
            }
            id = id.checked_add(1)?;
        }
        Some(id)
    }

    /// The longest entry that covers a prefix of `key` up to one of its `/`, and the rest of the
    /// key from that `/` on. A wildcard key has none (see the module documentation).
    fn longest_prefix<'k>(&self, key: &'k str) -> Option<(ExprId, &'k str)> {
        if is_wild(key) {
            return None;
        }
        let bytes = key.as_bytes();
        let mut end = bytes.len();
        while let Some(slash) = bytes
            .get(..end)
            .and_then(|head| head.iter().rposition(|byte| *byte == b'/'))
        {
            // `/` is one byte of UTF-8, so both halves are on a character boundary.
            if let (Some(head), Some(rest)) = (key.get(..slash), key.get(slash..)) {
                if let Some(id) = self.id_of(head) {
                    return Some((id, rest));
                }
            }
            end = slash;
        }
        None
    }

    /// Whether a node that holds the dictionary names `key` by an entry alone.
    #[cfg(feature = "group-key-form")]
    pub fn names_entry(&self, key: &str) -> bool {
        matches!(self.shared_wire(key), KeyWire::Shared { suffix: None, .. })
    }

    /// How `key` goes to a group whose nodes hold the dictionary ([`Self::shared_wire`]): `None` for
    /// one no entry names for less than its text.
    #[cfg(feature = "group-key-form")]
    pub fn group_key<'k>(&self, key: &'k str) -> Option<crate::declare_form::GroupKey<'k>> {
        match self.shared_wire(key) {
            KeyWire::Shared { id, suffix } => Some(crate::declare_form::GroupKey {
                mapping_id: id,
                suffix,
            }),
            KeyWire::Declared | KeyWire::Literal => None,
        }
    }

    /// How `key` goes on the wire under `shared`: whichever of its id, an id and the rest of the
    /// key, and the literal costs the fewest bytes of wireexpr, the id first and the literal last
    /// when two cost the same.
    pub fn shared_wire<'k>(&self, key: &'k str) -> KeyWire<'k> {
        let literal = literal_cost(key);
        if let Some(id) = self.id_of(key) {
            if id_cost(id, None) <= literal {
                return KeyWire::Shared { id, suffix: None };
            }
        }
        match self.longest_prefix(key) {
            Some((id, rest)) if id_cost(id, Some(rest)) <= literal => KeyWire::Shared {
                id,
                suffix: Some(rest),
            },
            _ => KeyWire::Literal,
        }
    }
}

/// How a sender names a key on the wire to one peer.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum KeyWire<'k> {
    /// As the sender names it without a dictionary: the key expression it declared, or the
    /// literal. This is upstream's form, and the bytes are the ones a build without the
    /// dictionary sends.
    Declared,
    /// The whole key, under id 0.
    Literal,
    /// The dictionary's id with `M=1`, and the rest of the key after the entry when the entry
    /// covers a prefix of it. No declaration precedes it.
    Shared {
        /// The dictionary's id.
        id: ExprId,
        /// The rest of the key, from the `/` after the entry; `None` when the entry is the key.
        suffix: Option<&'k str>,
    },
}

/// How a link names the keys it sends its peer ([`LinkKeys::naming`]): the `key-wire-form` stated for
/// it as its build reads it, or the one it falls back to once its peer is known not to read that one.
/// A type of its own over the one list of forms, as a build whose domain is one form falls back to
/// another all the same: read by that domain again, as a stated form is, the fallback would be the form
/// the peer does not read.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct KeyNaming(pub KeyWireForm);

impl KeyNaming {
    /// How a link stated `form` names keys while its peer reads that form.
    pub fn of(form: KeyWireForm) -> Self {
        Self(form.in_build())
    }
}

/// How `key` goes on the wire to a peer over a link that names keys as `naming` says. `named` is
/// the id the sender names the whole key by, 0 where it names it by none:
/// one of the dictionary's is the dictionary's id for the key, as a node declares no other key
/// under it ([`crate::session_tables::SessionTables::hold_shared_key_ids`]), and no name costs less, so under `shared` the
/// key goes as the sender names it. `peer_is_router` is what the peer announced at its handshake: a
/// router is sent the declared form under `shared`.
#[cfg(feature = "shared-key-ids")]
pub fn key_wire<'k>(
    naming: KeyNaming,
    ids: &KeyIds,
    key: &'k str,
    named: ExprId,
    peer_is_router: bool,
) -> KeyWire<'k> {
    match naming {
        KeyNaming(KeyWireForm::Declared) => KeyWire::Declared,
        KeyNaming(KeyWireForm::Literal | KeyWireForm::OnUse) => KeyWire::Literal,
        KeyNaming(KeyWireForm::Shared) if peer_is_router || (named != 0 && ids.reserves(named)) => {
            KeyWire::Declared
        }
        KeyNaming(KeyWireForm::Shared) => ids.shared_wire(key),
    }
}

/// Whether a session may open under `form`, holding a dictionary when `holds_dictionary`: `shared`
/// needs one, and no other form does; `on-use` needs a build that carries it.
pub fn check_open(form: KeyWireForm, holds_dictionary: bool) -> Result<(), KeyIdsRefused> {
    match (form, holds_dictionary) {
        (KeyWireForm::Shared, false) => Err(KeyIdsRefused::SharedWithoutDictionary),
        (KeyWireForm::OnUse, _) if !cfg!(feature = "keyexpr-declare-on-use") => {
            Err(KeyIdsRefused::OnUseNotCarried)
        }
        _ => Ok(()),
    }
}

/// Whether a session opened under `policy` may name the keys of its groups as its `group-key-form`
/// says: by the list its nodes share only where it holds one.
pub fn check_groups(policy: &SessionPolicy, holds_dictionary: bool) -> Result<(), KeyIdsRefused> {
    if policy.group_key_form() == GroupKeyForm::Shared && !holds_dictionary {
        return Err(KeyIdsRefused::GroupsWithoutDictionary);
    }
    Ok(())
}

/// The list a session reads the numbers of a group's members by (`group-key-form`), and what of a
/// member's JOIN decides whether it does.
#[cfg(feature = "group-key-form")]
#[derive(Debug, Clone)]
pub struct GroupList {
    ids: KeyIds,
    /// The list's digest, of no meaning where `has_digest` is not set.
    digest: u64,
    holders: ListHolders,
    has_digest: bool,
    forms: GroupForms,
}

/// What a session does with the list its group's nodes share ([`GroupList`]).
#[cfg(feature = "group-key-form")]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct GroupForms {
    /// Whether it names the keys of the group by the list, while every member has shown that it holds
    /// it ([`crate::peer_list`]).
    pub names: bool,
    /// Whether the deployment vouches, by a form of the group, that its members share the list: one that
    /// says none is told what it may ask for by the list alone
    /// (`MulticastDispatcher::shares_list`), and read by the list until it declares a number of its own
    /// ([`crate::peer_list::PeerList::may_hold`]).
    pub vouched: bool,
}

#[cfg(feature = "group-key-form")]
impl GroupList {
    /// The list `ids` of a session that reads the group's numbers by it as `forms` says.
    pub fn new(ids: KeyIds, forms: GroupForms) -> Self {
        let digest = ids.digest();
        Self {
            ids,
            digest: digest.unwrap_or(0),
            holders: ListHolders::NONE,
            has_digest: digest.is_some(),
            forms,
        }
    }

    /// This, the deployment stating that the nodes of `holders` hold the list.
    pub fn held_by(self, holders: ListHolders) -> Self {
        Self { holders, ..self }
    }

    /// Whether the deployment states that the node of `zid` holds the list.
    pub fn is_held_by(&self, zid: &crate::session_zid::SessionZid) -> bool {
        self.holders.has(zid)
    }

    /// The entries, whatever the session names by them.
    pub fn entries(&self) -> &KeyIds {
        &self.ids
    }

    /// What the session does with the list.
    pub fn forms(&self) -> GroupForms {
        self.forms
    }

    /// The entries where the session names the keys of the group by them.
    pub fn naming(&self) -> Option<&KeyIds> {
        self.forms.names.then_some(&self.ids)
    }

    /// How the session names `key` to the group, `None` where it names no key by the list. `told` is
    /// how the session's tables name it, an id and what follows it: one of the list's alone is the
    /// key's, as the session declares no other under it. In full where not every member of the group
    /// `holds` the list, and where no entry names the key: the group is told no declaration of a
    /// number, as a member that joined since it, or that lost it, would not know the number.
    pub fn name<'k>(
        &self,
        key: &'k str,
        told: (ExprId, Option<&'k str>),
        holds: bool,
    ) -> Option<crate::declare_form::GroupKey<'k>> {
        let ids = self.naming()?;
        let (id, rest) = told;
        let by_list = match rest {
            _ if !holds => None,
            None if id != 0 && ids.reserves(id) => Some(crate::declare_form::GroupKey {
                mapping_id: id,
                suffix: None,
            }),
            _ => ids.group_key(key),
        };
        Some(by_list.unwrap_or(crate::declare_form::GroupKey::literal(key)))
    }

    /// `named` as the group is named it, by the list or in full as [`Self::name`] says: `None` where
    /// the session names no key by the list.
    pub fn renamed<'k>(
        &self,
        named: crate::named_key::NamedKey<'k>,
        holds: bool,
    ) -> Option<crate::named_key::NamedKey<'k>> {
        let text = named.text();
        let ids = self.naming()?;
        let Some(key) = ids.group_key(text).filter(|_| holds) else {
            return crate::named_key::NamedKey::literal(text);
        };
        let of_entry = text.len().checked_sub(key.suffix.map_or(0, str::len))?;
        crate::named_key::NamedKey::under(
            text,
            crate::named_key::Prefix::of(
                crate::wire_key::MappedId::new(key.mapping_id)?,
                text.get(..of_entry)?,
            ),
        )
    }

    /// What the session's JOIN says of the list: nothing where it names no key by it.
    pub fn said(&self) -> Option<u64> {
        (self.has_digest && self.forms.names).then_some(self.digest)
    }

    /// Whether `told`, which a member's JOIN says, is this list's.
    pub fn is(&self, told: u64) -> bool {
        self.has_digest && self.digest == told
    }
}

/// The key a request was sent under, as it arrived: its id (0 for a literal), the rest of the key
/// after the id, and its `M` bit (`sender_mapping`: the id is in the requester's space).
#[cfg(feature = "shared-key-ids")]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RequestKey<'k> {
    /// The id, 0 for a literal.
    pub id: ExprId,
    /// What followed the id.
    pub suffix: Option<&'k str>,
    /// The `M` bit: set when the id is in the sender's space.
    pub sender_mapping: bool,
}

/// How a reply names its key.
#[cfg(feature = "shared-key-ids")]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ReplyKey<'k> {
    /// The whole key, under id 0: what a reply carries without the dictionary.
    Literal,
    /// The request's id and rest, with the `M` bit the reply's sender gives it.
    Mirrored {
        /// The request's id.
        id: ExprId,
        /// The rest of the key after the id, as the request carried it.
        suffix: Option<&'k str>,
        /// The reply's `M` bit, the request's flipped.
        sender_mapping: bool,
    },
}

/// How a reply on `reply` to a request on `query_key` names its key under `form`, the
/// `key-wire-form` policy's value for the link the request came on.
///
/// Under `shared` a reply on the query's own key repeats the request's form: an id in the
/// requester's space, which the requester sent with `M=1` as the space of the sender and reads
/// back with `M=0` as the space of the receiver. Any other reply, a request sent as the literal,
/// and every other form keep the literal.
#[cfg(feature = "shared-key-ids")]
pub fn reply_key<'k>(
    naming: KeyNaming,
    request: RequestKey<'_>,
    query_key: &str,
    reply: &'k str,
) -> ReplyKey<'k> {
    if naming != KeyNaming(KeyWireForm::Shared) || request.id == 0 || reply != query_key {
        return ReplyKey::Literal;
    }
    // The request's rest is the tail of the query's key, which is the reply's key.
    let rest_len = request.suffix.map_or(0, str::len);
    let Some(rest) = reply
        .len()
        .checked_sub(rest_len)
        .and_then(|start| reply.get(start..))
    else {
        return ReplyKey::Literal;
    };
    ReplyKey::Mirrored {
        id: request.id,
        suffix: (!rest.is_empty()).then_some(rest),
        sender_mapping: !request.sender_mapping,
    }
}

/// The `key-wire-form` of each link of a session: the session's value, and the links whose value
/// a deployment states apart from it, each by where the configuration lists its endpoint.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LinkKeyForms {
    session: KeyWireForm,
    links: alloc::boxed::Box<[(EndpointAt, KeyWireForm)]>,
    holders: ListHolders,
}

impl LinkKeyForms {
    /// The forms of a session whose links take `session` but those `links` name by the locator the
    /// configuration writes, each bound to every one of `rows`, where the configuration lists an
    /// endpoint and its text as it writes it, of that text. Refused when a locator is named twice,
    /// or when any of the forms is `shared` and the session holds no dictionary
    /// (`holds_dictionary`).
    pub fn new<'e>(
        session: KeyWireForm,
        links: &[(String, KeyWireForm)],
        holds_dictionary: bool,
        rows: impl Iterator<Item = (EndpointAt, &'e str)> + Clone,
    ) -> Result<Self, KeyIdsRefused> {
        Self::judge(session, links, holds_dictionary)?;
        if links.is_empty() {
            return Ok(Self::session_only(session));
        }
        Self::bound(session, links, rows).map_err(|HeapRefused| KeyIdsRefused::NoRoom)
    }

    /// The forms [`Self::new`] judged, each bound to its rows. Out of line: an open that states no
    /// link apart, as most state none, stands on none of this frame.
    #[inline(never)]
    fn bound<'e>(
        session: KeyWireForm,
        links: &[(String, KeyWireForm)],
        rows: impl Iterator<Item = (EndpointAt, &'e str)> + Clone,
    ) -> Result<Self, HeapRefused> {
        let bound = rows.filter_map(|(at, text)| {
            let (_, form) = links.iter().find(|(stated, _)| stated == text)?;
            Some((at, *form))
        });
        // Taken as long as they are, so the boxed rows ask the heap for nothing again.
        let mut links = Vec::new();
        let count = bound.clone().count();
        links.try_reserve_exact(count).map_err(|_| HeapRefused)?;
        links.extend(bound);
        Ok(Self {
            session,
            links: links.into_boxed_slice(),
            holders: ListHolders::NONE,
        })
    }

    /// The nodes the deployment states to hold the session's dictionary.
    pub fn holders(&self) -> &ListHolders {
        &self.holders
    }

    /// Whether [`Self::new`] takes the same, with nothing made of it.
    fn judge(
        session: KeyWireForm,
        links: &[(String, KeyWireForm)],
        holds_dictionary: bool,
    ) -> Result<(), KeyIdsRefused> {
        check_open(session, holds_dictionary)?;
        for (at, (locator, form)) in links.iter().enumerate() {
            check_open(*form, holds_dictionary)?;
            let before = links.get(..at).unwrap_or_default();
            if before.iter().any(|(other, _)| other == locator) {
                return Err(KeyIdsRefused::DuplicateLink {
                    locator: heap_text_copy(locator).ok_or(KeyIdsRefused::NoRoom)?,
                });
            }
        }
        Ok(())
    }

    /// The form of the link to the endpoint `at`: the one stated for it, or the session's. A link of
    /// no endpoint takes the session's.
    pub fn form_of(&self, at: Option<EndpointAt>) -> KeyWireForm {
        at.and_then(|at| {
            self.links
                .iter()
                .find(|(stated, _)| *stated == at)
                .map(|(_, form)| *form)
        })
        .unwrap_or(self.session)
    }

    /// Every link at `session`, no link stated apart and nothing checked: the forms of a session
    /// opened with no key ids, whose open refuses `shared` before any link exists.
    pub fn session_only(session: KeyWireForm) -> Self {
        Self {
            session,
            links: alloc::boxed::Box::default(),
            holders: ListHolders::NONE,
        }
    }

    /// The session's form, which a link no statement names takes.
    pub fn session(&self) -> KeyWireForm {
        self.session.in_build()
    }

    /// Whether every link of the session names keys by the dictionary: the session's form and each
    /// form stated apart are `shared`.
    pub fn every_link_shared(&self) -> bool {
        self.session() == KeyWireForm::Shared
            && self
                .links
                .iter()
                .all(|(_, form)| form.in_build() == KeyWireForm::Shared)
    }

    /// Whether the session or any link of it is `on-use`: what an engine that declares every key
    /// expression at once refuses.
    pub fn declares_on_use(&self) -> bool {
        self.session() == KeyWireForm::OnUse
            || self
                .links
                .iter()
                .any(|(_, form)| form.in_build() == KeyWireForm::OnUse)
    }

    /// Whether any link of the session may name a key otherwise than upstream does: a form other
    /// than `declared`, for the session or for a link.
    pub fn departs_from_declared(&self) -> bool {
        self.session() != KeyWireForm::Declared
            || self
                .links
                .iter()
                .any(|(_, form)| form.in_build() != KeyWireForm::Declared)
    }
}

/// What a session is opened with: the dictionary, when it is given one, and the links whose
/// key-wire form a deployment states apart from the session's (`zext_config_set_key_wire_form`),
/// each named by the locator the configuration dials or listens on.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct KeyIdsAtOpen {
    /// The dictionary.
    #[cfg(feature = "shared-key-ids")]
    pub ids: Option<KeyIds>,
    /// The links' own forms, by locator.
    pub links: Vec<(String, KeyWireForm)>,
    /// The nodes stated to hold the dictionary.
    pub holders: ListHolders,
}

impl KeyIdsAtOpen {
    /// The forms of the session's links, the endpoints of `rows` among them, when the session's own
    /// form is `session`: refused as [`LinkKeyForms::new`] refuses.
    pub fn forms<'e>(
        &self,
        session: KeyWireForm,
        rows: impl Iterator<Item = (EndpointAt, &'e str)> + Clone,
    ) -> Result<LinkKeyForms, KeyIdsRefused> {
        let forms = LinkKeyForms::new(session, &self.links, self.holds_dictionary(), rows)?;
        Ok(LinkKeyForms {
            holders: self.holders.clone(),
            ..forms
        })
    }

    /// Whether the open hands the session a dictionary, one of an entry at least: never in a build
    /// without one.
    pub fn holds_dictionary(&self) -> bool {
        #[cfg(feature = "shared-key-ids")]
        {
            self.ids.as_ref().is_some_and(|ids| !ids.is_empty())
        }
        #[cfg(not(feature = "shared-key-ids"))]
        {
            false
        }
    }

    /// The forms of the session's links under `policy`: refused as [`Self::forms`] refuses its
    /// `key-wire-form`. What every open of a session with the dictionary asks. Its
    /// `liveliness-interest-keyexprs` is no part of the judgement: `omit` costs a link that names
    /// keys otherwise than by the dictionary the peer's answers named whole, and refuses nothing.
    pub fn forms_under<'e>(
        &self,
        policy: &SessionPolicy,
        rows: impl Iterator<Item = (EndpointAt, &'e str)> + Clone,
    ) -> Result<LinkKeyForms, KeyIdsRefused> {
        #[cfg(feature = "carries-group-key-form")]
        check_groups(policy, self.holds_dictionary())?;
        #[cfg(feature = "group-key-form")]
        self.holders.check()?;
        self.forms(policy.key_wire_form(), rows)
    }

    /// Whether [`Self::forms_under`] of `policy` makes the forms, with none made: what an open asks
    /// before it hands the statements to the engine that makes them.
    pub fn check_under(&self, policy: &SessionPolicy) -> Result<(), KeyIdsRefused> {
        #[cfg(feature = "carries-group-key-form")]
        check_groups(policy, self.holds_dictionary())?;
        #[cfg(feature = "group-key-form")]
        self.holders.check()?;
        LinkKeyForms::judge(policy.key_wire_form(), &self.links, self.holds_dictionary())
    }

    /// Whether a session opened under `limits` may be handed the dictionary: refused as
    /// [`KeyIds::within`] refuses it under the session's `MAX_SHARED_KEY_IDS`. No dictionary is
    /// within every limit.
    #[cfg(feature = "shared-key-ids")]
    pub fn check_limits(&self, limits: &SessionLimits) -> Result<(), KeyIdsRefused> {
        match &self.ids {
            Some(ids) => ids.within(limits.max_shared_key_ids()),
            None => Ok(()),
        }
    }

    /// These key ids again, or the refusal of a heap with no room for the forms: the dictionary and
    /// its holders are shared.
    pub fn try_copy(&self) -> Result<Self, HeapRefused> {
        let mut links = Vec::new();
        links
            .try_reserve_exact(self.links.len())
            .map_err(|_| HeapRefused)?;
        for (locator, form) in &self.links {
            links.push((heap_text_copy(locator).ok_or(HeapRefused)?, *form));
        }
        Ok(Self {
            #[cfg(feature = "shared-key-ids")]
            ids: self.ids.clone(),
            links,
            holders: self.holders.clone(),
        })
    }

    /// State `form` for the link to `locator`, in place of a form stated for it before: refused,
    /// with every form as it was, where the heap has no room for it.
    pub fn set_link(&mut self, locator: &str, form: KeyWireForm) -> Result<(), HeapRefused> {
        let own = heap_text_copy(locator).ok_or(HeapRefused)?;
        self.links.try_reserve(1).map_err(|_| HeapRefused)?;
        self.links.retain(|(stated, _)| stated != locator);
        self.links.push((own, form));
        Ok(())
    }

    /// What the open's caller states (`self`) over what the configuration document states
    /// (`document`), the order the policies are composed in: the caller's dictionary in place of
    /// the document's when the caller states one, and the form the caller states for an endpoint
    /// in place of the document's for the same endpoint. What the caller does not state is the
    /// document's. Refused where the heap has no room for a form.
    pub fn over(&self, document: KeyIdsAtOpen) -> Result<KeyIdsAtOpen, HeapRefused> {
        let mut composed = document;
        #[cfg(feature = "shared-key-ids")]
        if let Some(ids) = &self.ids {
            composed.ids = Some(ids.clone());
        }
        for (locator, form) in &self.links {
            composed.set_link(locator, *form)?;
        }
        if self.holders != ListHolders::NONE {
            composed.holders = self.holders.clone();
        }
        Ok(composed)
    }
}

/// The two lists of `zext/key-ids`, by the paths a refusal names them with.
#[cfg(feature = "shared-key-ids")]
const DICTIONARY: &str = crate::ext_member!("key-ids/dictionary");
const LINKS: &str = crate::ext_member!("key-ids/links");
#[cfg(feature = "group-key-form")]
const HOLDERS: &str = crate::ext_member!("key-ids/holders");

/// The key ids the `zext/key-ids` member `value` of a document states, each refusal of it pushed
/// onto `refusals` as the document's ([`KeyIdsReason`]): the reader of the `zext` member
/// (`crate::policy_document`) calls it, so a refused part of the member refuses the document as
/// a refused policy does. `in_domain` is the build's domain of `key-wire-form`
/// ([`form_in_domain`]). What it returns is the caller's to drop when a refusal was pushed.
///
/// `dictionary` is a list of `{ id, key }`, `links` a list of `{ locator, form }` and `holders`, in a
/// build with `group-key-form`, a list of zids as text ([`ListHolders`]); any may be left out. An empty dictionary is no dictionary, as the door that hands one over with no
/// entry takes one back.
pub(crate) fn read_document_member<'a>(
    value: &'a Json5Value,
    in_domain: impl Fn(KeyWireForm) -> bool,
    refusals: &mut Refusals<'a>,
) -> KeyIdsAtOpen {
    let mut read = KeyIdsAtOpen::default();
    let Json5Value::Object(members) = value else {
        refusals.push(Refusal {
            layer: Origin::Document,
            reason: Reason::NotAnObject {
                member: crate::ext_member!("key-ids"),
            },
        });
        return read;
    };
    #[cfg(feature = "shared-key-ids")]
    let mut dictionary = false;
    let mut links = false;
    #[cfg(feature = "group-key-form")]
    let mut holders = false;
    for (key, value) in members {
        match key.as_str() {
            #[cfg(feature = "shared-key-ids")]
            "dictionary" => {
                if dictionary {
                    refusals.push(Refusal {
                        layer: Origin::Document,
                        reason: Reason::MemberStatedTwice { member: DICTIONARY },
                    });
                }
                dictionary = true;
                read.ids = read_dictionary(value, refusals);
            }
            // The forms alone hold no dictionary to read the list into.
            #[cfg(not(feature = "shared-key-ids"))]
            "dictionary" => refuse(refusals, KeyIdsReason::DictionaryNotInBuild),
            "links" => {
                if links {
                    refusals.push(Refusal {
                        layer: Origin::Document,
                        reason: Reason::MemberStatedTwice { member: LINKS },
                    });
                }
                links = true;
                read.links = read_links(value, &in_domain, refusals);
            }
            #[cfg(feature = "group-key-form")]
            "holders" => {
                if holders {
                    refusals.push(Refusal {
                        layer: Origin::Document,
                        reason: Reason::MemberStatedTwice { member: HOLDERS },
                    });
                }
                holders = true;
                read.holders = read_holders(value, refusals);
            }
            other => refuse(refusals, KeyIdsReason::UnknownMember { member: other }),
        }
    }
    read
}

/// `reason` pushed onto `refusals` as the document's.
fn refuse<'a>(refusals: &mut Refusals<'a>, reason: KeyIdsReason<'a>) {
    refusals.push(Refusal {
        layer: Origin::Document,
        reason: Reason::KeyIds(reason),
    });
}

/// The dictionary `zext/key-ids/dictionary` states, or `None` when it states no entry or a
/// refusal of it was pushed.
#[cfg(feature = "shared-key-ids")]
fn read_dictionary<'a>(value: &'a Json5Value, refusals: &mut Refusals<'a>) -> Option<KeyIds> {
    let Json5Value::Array(items) = value else {
        refuse(refusals, KeyIdsReason::NotAnArray { member: DICTIONARY });
        return None;
    };
    let found_before = refusals.found();
    let mut entries: Vec<(usize, ExprId, &'a str)> = Vec::with_capacity(items.len());
    for (at, item) in items.iter().enumerate() {
        let Some((id, key)) = two_fields(DICTIONARY, at, item, ["id", "key"], refusals) else {
            continue;
        };
        let id = match id {
            Json5Value::Number(text) => {
                number_as_u64(text).and_then(|number| ExprId::try_from(number).ok())
            }
            _ => None,
        };
        if id.is_none() {
            refuse(refusals, KeyIdsReason::NotAnId { at });
        }
        let key = match key {
            Json5Value::String(text) => Some(text.as_str()),
            _ => {
                refuse(
                    refusals,
                    KeyIdsReason::NotAString {
                        member: DICTIONARY,
                        at,
                        field: "key",
                    },
                );
                None
            }
        };
        if let (Some(id), Some(key)) = (id, key) {
            entries.push((at, id, key));
        }
    }
    // How many entries the document may state is the limit it resolves to, which the resolution
    // judges once the limits are composed (`crate::policy_document`).
    let ids = KeyIds::of_given(&entries);
    if ids.is_none() {
        let found = refusals.found();
        // One the heap had no room to judge is refused below as one it had no room to hold.
        let _ = dictionary_faults(&entries, |fault| refuse(refusals, fault.reason()));
        if refusals.found() == found {
            refuse(refusals, KeyIdsReason::NoRoom);
        }
    }
    if refusals.found() != found_before || entries.is_empty() {
        return None;
    }
    ids
}

/// The nodes `zext/key-ids/holders` states, in its order. Which of them no open takes is judged there
/// (`ListHolders::check`), where the log is told why.
#[cfg(feature = "group-key-form")]
fn read_holders<'a>(value: &'a Json5Value, refusals: &mut Refusals<'a>) -> ListHolders {
    let Json5Value::Array(items) = value else {
        refuse(refusals, KeyIdsReason::NotAnArray { member: HOLDERS });
        return ListHolders::NONE;
    };
    let mut zids = Vec::new();
    if zids.try_reserve_exact(items.len()).is_err() {
        refuse(refusals, KeyIdsReason::NoRoom);
        return ListHolders::NONE;
    }
    for (at, item) in items.iter().enumerate() {
        let zid = match item {
            Json5Value::String(text) => ListHolders::zid_of(text),
            _ => None,
        };
        match zid {
            Some(zid) => zids.push(zid),
            None => refuse(refusals, KeyIdsReason::NotAZid { at }),
        }
    }
    ListHolders::new(zids).unwrap_or_else(|HeapRefused| {
        refuse(refusals, KeyIdsReason::NoRoom);
        ListHolders::NONE
    })
}

/// The endpoints' forms `zext/key-ids/links` states, in its order.
fn read_links<'a>(
    value: &'a Json5Value,
    in_domain: &impl Fn(KeyWireForm) -> bool,
    refusals: &mut Refusals<'a>,
) -> Vec<(String, KeyWireForm)> {
    let mut links = Vec::new();
    let Json5Value::Array(items) = value else {
        refuse(refusals, KeyIdsReason::NotAnArray { member: LINKS });
        return links;
    };
    let mut stated: Vec<&'a str> = Vec::with_capacity(items.len());
    for (at, item) in items.iter().enumerate() {
        let Some((locator, form)) = two_fields(LINKS, at, item, ["locator", "form"], refusals)
        else {
            continue;
        };
        let locator = match locator {
            Json5Value::String(text) if text.is_empty() => {
                refuse(refusals, KeyIdsReason::EmptyLocator { at });
                None
            }
            Json5Value::String(text) => Some(text.as_str()),
            _ => {
                refuse(
                    refusals,
                    KeyIdsReason::NotAString {
                        member: LINKS,
                        at,
                        field: "locator",
                    },
                );
                None
            }
        };
        let form = match form {
            Json5Value::String(text) => Some(text.as_str()),
            _ => {
                refuse(
                    refusals,
                    KeyIdsReason::NotAString {
                        member: LINKS,
                        at,
                        field: "form",
                    },
                );
                None
            }
        };
        let (Some(locator), Some(form)) = (locator, form) else {
            continue;
        };
        if stated.contains(&locator) {
            refuse(refusals, KeyIdsReason::LinkStatedTwice { locator });
            continue;
        }
        stated.push(locator);
        match key_wire_form_named(form) {
            None => refuse(refusals, KeyIdsReason::UnknownForm { locator, form }),
            Some(named) if !in_domain(named) => {
                refuse(refusals, KeyIdsReason::FormOutsideDomain { locator, form });
            }
            Some(named) => links.push((String::from(locator), named)),
        }
    }
    links
}

/// The two fields `names` of entry `at` of the list `member`, or `None` with each refusal of
/// its shape pushed: an entry that is not an object, a field it lacks, a field the entries of
/// the list do not have, a field stated twice.
fn two_fields<'a>(
    member: &'static str,
    at: usize,
    item: &'a Json5Value,
    names: [&'static str; 2],
    refusals: &mut Refusals<'a>,
) -> Option<(&'a Json5Value, &'a Json5Value)> {
    let Json5Value::Object(fields) = item else {
        refuse(refusals, KeyIdsReason::EntryNotAnObject { member, at });
        return None;
    };
    let mut found: [Option<&'a Json5Value>; 2] = [None, None];
    let mut whole = true;
    for (field, value) in fields {
        let named = names
            .iter()
            .zip(found.iter_mut())
            .find(|(name, _)| **name == field.as_str());
        match named {
            Some((name, slot)) if slot.is_some() => {
                refuse(
                    refusals,
                    KeyIdsReason::FieldStatedTwice {
                        member,
                        at,
                        field: name,
                    },
                );
                whole = false;
            }
            Some((_, slot)) => *slot = Some(value),
            None => {
                refuse(
                    refusals,
                    KeyIdsReason::UnknownField {
                        member,
                        at,
                        field: field.as_str(),
                    },
                );
                whole = false;
            }
        }
    }
    for (name, value) in names.into_iter().zip(found) {
        if value.is_none() {
            refuse(
                refusals,
                KeyIdsReason::MissingField {
                    member,
                    at,
                    field: name,
                },
            );
        }
    }
    match found {
        [Some(first), Some(second)] if whole => Some((first, second)),
        _ => None,
    }
}

/// The key ids the `zext/key-ids` member whose value `lex` is at states, read with no tree: the
/// member is walked once, each entry of its lists decoded into the row it names, and `lex` is left
/// past the member. What it accepts and what it refuses are `read_document_member`'s rules,
/// refused whole at the first: a shape that is not an object of lists of objects, a member or a
/// field not read or stated twice, an id that is no wire id, a text that is no string, the faults
/// of a dictionary (`dictionary_faults`), an empty locator, a locator stated twice, a form
/// the build's domain `in_domain` leaves out, and a holder that spells no zid. The member nests at most `max_depth` deep, itself
/// being 1, as [`Lexer::skip_value`] bounds a value. The door that reads a member this way answers
/// one code for every refusal, so it carries no reason: the reasons are the tree reader's
/// (`read_document_member`), whose rules it applies. `reading` is what a dictionary is read by.
pub fn read_member_in(
    lex: &mut Lexer<'_>,
    max_depth: usize,
    reading: DictionaryReading<'_>,
    in_domain: impl Fn(KeyWireForm) -> bool,
) -> Result<KeyIdsAtOpen, Refused> {
    let mut read = KeyIdsAtOpen::default();
    let depth = max_depth.checked_sub(1).ok_or(Refused::Value)?;
    open_object(lex)?;
    #[cfg(feature = "shared-key-ids")]
    let mut dictionary = false;
    #[cfg(not(feature = "shared-key-ids"))]
    let _ = reading;
    let mut links = false;
    #[cfg(feature = "group-key-form")]
    let mut holders = false;
    while let Some(name) = lex.next_member()? {
        #[cfg(feature = "group-key-form")]
        if name.eq_str("holders") {
            first(&mut holders)?;
            read.holders = lexed_holders(lex, depth)?;
            after_member(lex)?;
            continue;
        }
        #[cfg(feature = "shared-key-ids")]
        if name.eq_str("dictionary") {
            first(&mut dictionary)?;
            read.ids = lexed_dictionary(lex, depth, reading)?;
            after_member(lex)?;
            continue;
        }
        if name.eq_str("links") {
            first(&mut links)?;
            read.links = lexed_links(lex, depth, &in_domain)?;
        } else {
            return Err(Refused::Value);
        }
        after_member(lex)?;
    }
    Ok(read)
}

/// What a dictionary of a document is read by.
#[derive(Clone, Copy)]
pub struct DictionaryReading<'r> {
    /// The document, whose places the lexer names.
    #[cfg(feature = "shared-key-ids")]
    document: &'r str,
    #[cfg(feature = "shared-key-ids")]
    door: Option<BlockDoor>,
    /// The dictionary a list is known by ([`KeyIds::live`]).
    #[cfg(feature = "shared-key-ids")]
    live: Option<&'r KeyIds>,
    #[cfg(not(feature = "shared-key-ids"))]
    of: core::marker::PhantomData<&'r str>,
}

impl<'r> DictionaryReading<'r> {
    /// Of `document`, the block of the dictionary taken at `door`, or of the heap for none.
    pub const fn of(document: &'r str, door: Option<BlockDoor>) -> Self {
        #[cfg(not(feature = "shared-key-ids"))]
        let _ = (document, door);
        Self {
            #[cfg(feature = "shared-key-ids")]
            document,
            #[cfg(feature = "shared-key-ids")]
            door,
            #[cfg(feature = "shared-key-ids")]
            live: None,
            #[cfg(not(feature = "shared-key-ids"))]
            of: core::marker::PhantomData,
        }
    }

    /// The dictionary `live` answered in place of one read, where the list is its.
    #[cfg(feature = "shared-key-ids")]
    #[must_use]
    pub const fn beside(self, live: Option<&'r KeyIds>) -> Self {
        Self { live, ..self }
    }
}

/// `zext/key-ids/dictionary` at `lex`: `None` for a list of no entry, as the tree reader reads it.
/// A list written as `live`'s is `live`, stepped over by its bytes alone; one that departs from it
/// is read from the first entry that differs; and one that names the same keys by the same ids is
/// `live` too.
#[cfg(feature = "shared-key-ids")]
fn lexed_dictionary(
    lex: &mut Lexer<'_>,
    depth: usize,
    reading: DictionaryReading<'_>,
) -> Result<Option<KeyIds>, Refused> {
    let DictionaryReading {
        document,
        door,
        live,
    } = reading;
    const ENTRY: [RowMember; 2] = [
        RowMember {
            name: "id",
            value: RowValue::Whole,
        },
        RowMember {
            name: "key",
            value: RowValue::Text,
        },
    ];
    lex.next_token()?;
    // The live dictionary has an entry, so its list nests two deep.
    let known = live.filter(|_| depth >= 2);
    if let Some(ids) = known.filter(|ids| ids.list().is_some_and(|list| lex.passes(list))) {
        return Ok(Some(ids.clone()));
    }
    let from = lex.pos();
    let mut placing = Placing::new(document, from, door);
    let alike = known.and_then(|ids| placing.place_alike(ids));
    let mut take = |row: &mut Row<'_>| {
        let id = row.whole(0).and_then(|id| ExprId::try_from(id).ok());
        let (Some(id), Some(key)) = (id, row.written(1)) else {
            return Err(Refused::Value);
        };
        match placing.place_written(id, key, key.at(), row.end()) {
            Some(()) => Ok(()),
            None if placing.no_room => Err(Refused::NoRoom),
            None => Err(Refused::Value),
        }
    };
    match alike.and_then(|alike| document.get(from..alike)) {
        Some(alike) if lex.passes(alike) => {
            after_element(lex)?;
            read_more_rows(lex, depth, &ENTRY, &mut take)?;
        }
        _ => read_rows(lex, depth, &ENTRY, &mut take)?,
    }
    if placing.ids.is_none() {
        return Ok(None);
    }
    // Every entry is placed: what is left to refuse is the room for their text.
    let read = placing.made(lex.pos()).ok_or(Refused::NoRoom)?;
    Ok(Some(match live {
        Some(live) if *live == read => live.clone(),
        _ => read,
    }))
}

/// `zext/key-ids/holders` at `lex`, in its order.
#[cfg(feature = "group-key-form")]
fn lexed_holders(lex: &mut Lexer<'_>, depth: usize) -> Result<ListHolders, Refused> {
    use crate::json5_rows::{next_element, open_list, read_text};
    let mut zids = Vec::new();
    lex.next_token()?;
    open_list(lex, depth)?;
    while next_element(lex)? {
        let zid = ListHolders::zid_of(&read_text(lex)?).ok_or(Refused::Value)?;
        push_heap_row(&mut zids, zid).map_err(|_| Refused::NoRoom)?;
        after_element(lex)?;
    }
    ListHolders::new(zids).map_err(|HeapRefused| Refused::NoRoom)
}

/// `zext/key-ids/links` at `lex`, in its order.
fn lexed_links(
    lex: &mut Lexer<'_>,
    depth: usize,
    in_domain: &impl Fn(KeyWireForm) -> bool,
) -> Result<Vec<(String, KeyWireForm)>, Refused> {
    const LINK: [RowMember; 2] = [
        RowMember {
            name: "locator",
            value: RowValue::Text,
        },
        RowMember {
            name: "form",
            value: RowValue::Text,
        },
    ];
    let mut links: Vec<(String, KeyWireForm)> = Vec::new();
    read_rows(lex, depth, &LINK, &mut |link| {
        let (Some(locator), Some(form)) = (link.text(0)?, link.text(1)?) else {
            return Err(Refused::Value);
        };
        if locator.is_empty() || links.iter().any(|(stated, _)| *stated == locator) {
            return Err(Refused::Value);
        }
        let form = key_wire_form_named(&form)
            .filter(|named| in_domain(*named))
            .ok_or(Refused::Value)?;
        push_heap_row(&mut links, (locator, form)).map_err(|_| Refused::NoRoom)
    })?;
    Ok(links)
}

/// The value of `key-wire-form` the text names, as the declaration spells it.
pub fn key_wire_form_named(text: &str) -> Option<KeyWireForm> {
    [
        KeyWireForm::Declared,
        KeyWireForm::Shared,
        KeyWireForm::Literal,
        KeyWireForm::OnUse,
    ]
    .into_iter()
    .find(|form| form.id() == text)
}

/// Whether the build's domain of `key-wire-form` allows `form`: what a statement of the value
/// for one link is held to, as a statement for the session is.
/// It reads the domain the build narrowed the policy to, not the build's default value, and holds
/// `on-use` to the build that carries it.
pub fn form_in_domain(form: KeyWireForm) -> bool {
    <KeyWireForm as crate::policy_binding::PolicyValue>::DOMAIN.contains(form)
        && (form != KeyWireForm::OnUse || cfg!(feature = "keyexpr-declare-on-use"))
}

/// The key form a request arrived under, kept until its `Final` for the replies that mirror it, in
/// eight bytes and no memory of the heap.
#[cfg(feature = "shared-key-ids")]
#[derive(Debug, Clone, Copy)]
struct NotedRequest {
    rid: crate::wire_id::RequestId,
    id: ExprId,
    /// The request's mapping bit in bit 0, and [`Self::mark`] of the rest of its key above it. A
    /// reply names its key by the id and the reply's own rest, so a rest of another text under
    /// the same mark is still named whole, and only in the shorter form.
    form: u16,
}

#[cfg(feature = "shared-key-ids")]
const _: () = assert!(core::mem::size_of::<NotedRequest>() == 8);

#[cfg(feature = "shared-key-ids")]
impl NotedRequest {
    /// A row no query is noted in, read by nothing.
    const NONE: Self = Self {
        rid: 0,
        id: 0,
        form: 0,
    };

    /// Fifteen bits of FNV-1a over `rest`, in the place [`Self::form`] keeps them.
    fn mark(rest: &str) -> u16 {
        let hash = rest.bytes().fold(0x811c_9dc5_u32, |hash, byte| {
            (hash ^ u32::from(byte)).wrapping_mul(0x0100_0193)
        });
        let [a, b, c, d] = hash.to_le_bytes();
        u16::from_le_bytes([a ^ c, b ^ d]) & !1
    }
}

/// What one link knows of the key ids: the link's key-wire form, and, in a build with the
/// dictionary, the dictionary and the key form of the queries it is answering. Held by the link's
/// session, installed by the engine that opened it before the link carries anything.
///
/// Laid out as declared (`repr(C)`), what a send names its key by first (`peer_row`, "Lines").
#[derive(Debug, Clone)]
#[repr(C)]
pub struct LinkKeys {
    #[cfg(feature = "shared-key-ids")]
    ids: Option<KeyIds>,
    #[cfg(feature = "shared-key-ids")]
    noted: u16,
    /// How many queries the link remembers the key form of at once: a query that is never ended
    /// gives way to the newest, so a peer cannot grow the table. The peer's queries, not this
    /// node's, so a limit of its own and not `MAX_PENDING_QUERIES`.
    #[cfg(feature = "shared-key-ids")]
    noted_requests: u16,
    /// The form the link was stated ([`Self::naming`]).
    form: KeyWireForm,
    #[cfg(feature = "shared-key-ids")]
    peer: PeerList,
    /// Whether the link may lose what it carries ([`Self::note_loses`]).
    #[cfg(feature = "shared-key-ids")]
    loses: bool,
    /// The queries kept, the oldest first: the first `noted` rows.
    #[cfg(feature = "shared-key-ids")]
    requests: [NotedRequest; caps::LINK_NOTED_REQUESTS],
    /// The entries of the dictionary the peer was declared on the link ([`Self::owes_entry`]).
    #[cfg(feature = "shared-key-ids")]
    told: ToldEntries,
    /// Under the `south-on-interest` value of `key-declaration-demand`, on a link of the
    /// `declared` form ([`Self::on_interest`]): the Interests in key expressions its peer holds.
    #[cfg(feature = "keyexpr-declare-on-interest")]
    asked: Option<AskedKeys>,
}

/// The Interests in key expressions a link's peer asked and has not ended, by id, each with the key
/// it asks for (`None`: every key), at most `bound` of them, as zenoh's face keeps them
/// (`zenoh/src/net/routing/dispatcher/face.rs` @
/// `pub(crate) remote_key_interests: HashMap<InterestId, Option<Arc<Resource>>>,`).
#[cfg(feature = "keyexpr-declare-on-interest")]
#[derive(Debug, Clone)]
struct AskedKeys {
    interests: Vec<(crate::wire_id::InterestId, Option<String>)>,
    bound: usize,
}

/// Which entries of the dictionary a link's peer was declared, a bit for each by its place
/// ([`KeyIds::place_of`]). One past the entries a session may be handed is never noted.
#[cfg(feature = "shared-key-ids")]
#[derive(Debug, Clone, Copy)]
struct ToldEntries([u32; caps::MAX_SHARED_KEY_IDS.div_ceil(32)]);

#[cfg(feature = "shared-key-ids")]
impl ToldEntries {
    const NONE: Self = Self([0; caps::MAX_SHARED_KEY_IDS.div_ceil(32)]);

    fn holds(&self, place: u16) -> bool {
        self.0
            .get(usize::from(place / 32))
            .is_some_and(|word| word & (1 << (place % 32)) != 0)
    }

    #[cfg(all(
        feature = "declare-keyexpr",
        any(test, all(feature = "storage-profile", feature = "session-unicast"))
    ))]
    fn note(&mut self, place: u16) {
        if let Some(word) = self.0.get_mut(usize::from(place / 32)) {
            *word |= 1 << (place % 32);
        }
    }
}

/// Which of the session's key expressions a link's peer is told the declarations of
/// ([`LinkKeys::keys_told`]).
#[cfg(feature = "shared-key-ids")]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum KeysTold {
    /// Every one, as upstream's peer is.
    Every,
    /// Those the dictionary does not name: the peer holds it.
    Outside,
    /// None as the node declares it: no message on the link names a key by an id outside the
    /// dictionary, and an entry of it is told just before the first message that names a key by it
    /// ([`LinkKeys::owes_entry`]).
    None,
}

#[cfg(feature = "shared-key-ids")]
impl KeysTold {
    /// Whether the peer is told the declaration of a key, `in_dictionary` whether the dictionary
    /// names it under the id it is declared by.
    pub const fn tells(self, in_dictionary: bool) -> bool {
        match self {
            Self::Every => true,
            Self::Outside => !in_dictionary,
            Self::None => false,
        }
    }
}

/// What a peer's Interest says of the key expressions it asks for, as a link that keeps them reads
/// it ([`LinkKeys::on_interest`]).
#[cfg(feature = "keyexpr-declare-on-interest")]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum KeyInterest<'k> {
    /// The Interest `id` asks for the key expressions that match `key` (`None`: every key), now
    /// and later or later only.
    Asks {
        /// The Interest's id.
        id: crate::wire_id::InterestId,
        /// The key it asks for, resolved; `None` for every key.
        key: Option<&'k str>,
    },
    /// The Interest `id` ended.
    Ends(crate::wire_id::InterestId),
}

impl LinkKeys {
    /// A link that names keys as `form` says and holds no dictionary: what a link is installed
    /// with in a build without one, where `shared` was refused at the open.
    pub fn of_form(form: KeyWireForm) -> Self {
        Self {
            #[cfg(feature = "shared-key-ids")]
            ids: None,
            form,
            #[cfg(feature = "shared-key-ids")]
            peer: PeerList::of_link(),
            #[cfg(feature = "shared-key-ids")]
            loses: false,
            #[cfg(feature = "shared-key-ids")]
            requests: [NotedRequest::NONE; caps::LINK_NOTED_REQUESTS],
            #[cfg(feature = "shared-key-ids")]
            told: ToldEntries::NONE,
            #[cfg(feature = "shared-key-ids")]
            noted: 0,
            #[cfg(feature = "shared-key-ids")]
            noted_requests: 1,
            #[cfg(feature = "keyexpr-declare-on-interest")]
            asked: None,
        }
    }

    /// A link that holds `ids`, names keys as `form` says, and remembers the key form of at most
    /// `noted_requests` queries, the session's `LINK_NOTED_REQUESTS`
    /// ([`crate::limits::SessionLimits::link_noted_requests`]), which its domain holds to the
    /// rows of the build. A count outside the domain is read as the nearest inside it.
    #[cfg(feature = "shared-key-ids")]
    pub fn new(ids: Option<KeyIds>, form: KeyWireForm, noted_requests: usize) -> Self {
        let bare = Self::of_form(form);
        let kept = noted_requests.clamp(1, bare.requests.len());
        Self {
            ids,
            noted_requests: u16::try_from(kept).unwrap_or(u16::MAX),
            ..bare
        }
    }

    /// The link under the `south-on-interest` value of `key-declaration-demand`, keeping at most
    /// `bound` of its peer's Interests in key expressions (`MAX_INBOUND_KEY_INTERESTS`). A link of
    /// the `declared` form is then told a key expression of this node only just before the first
    /// message that names a key by it, as zenoh tells a face one
    /// (`zenoh/src/net/routing/dispatcher/resource.rs` @
    /// `pub fn decl_key(res: &Arc<Resource>, face: &mut Arc<FaceState>) -> WireExpr<'static> {`),
    /// and a link to a node this one stands north of only where its peer asked for it
    /// ([`Self::asked_for`]). A link of another form names its keys as its form does.
    #[cfg(feature = "keyexpr-declare-on-interest")]
    pub fn on_interest(mut self, bound: usize) -> Self {
        if self.form.in_build() == KeyWireForm::Declared {
            self.asked = Some(AskedKeys {
                interests: Vec::new(),
                bound,
            });
        }
        self
    }

    /// Whether the link keeps its peer's Interests in key expressions ([`Self::on_interest`]).
    #[cfg(feature = "keyexpr-declare-on-interest")]
    pub fn keeps_key_interests(&self) -> bool {
        self.asked.is_some()
    }

    /// Read `interest`, an Interest of the peer's in key expressions: one that asks is kept in
    /// place of one kept under its id, and one past the link's bound is not kept; an end lets go
    /// of what was kept under its id. What the link was told under an Interest stays told after
    /// its end, as a zenoh face keeps the key it declared. Whether the link keeps it now. A link
    /// that keeps none ([`Self::keeps_key_interests`]) reads nothing.
    #[cfg(feature = "keyexpr-declare-on-interest")]
    pub fn note_key_interest(&mut self, interest: KeyInterest<'_>) -> bool {
        let Some(asked) = self.asked.as_mut() else {
            return false;
        };
        let id = match interest {
            KeyInterest::Asks { id, .. } | KeyInterest::Ends(id) => id,
        };
        asked.interests.retain(|(kept, _)| *kept != id);
        match interest {
            KeyInterest::Asks { key, .. } if asked.interests.len() < asked.bound => {
                asked.interests.push((id, key.map(String::from)));
                true
            }
            _ => false,
        }
    }

    /// Whether a key expression this node declared as `declared` may be told to the link, to a
    /// peer this node stands north of where `peer_is_south` says
    /// ([`crate::extbound::LinkEnds::stands_north`]): a link
    /// that keeps no Interest of its peer's, and one to a node north of this one or beside it,
    /// always, as zenoh tells a face of the north region; one to a node south of this one only
    /// where an Interest its peer holds asks for every key or for one that intersects it.
    #[cfg(feature = "keyexpr-declare-on-interest")]
    pub fn asked_for(&self, declared: &str, peer_is_south: bool) -> bool {
        match &self.asked {
            Some(asked) if peer_is_south => asked.interests.iter().any(|(_, key)| {
                key.as_deref()
                    .is_none_or(|key| crate::keyexpr_match::keyexpr_intersects(key, declared))
            }),
            _ => true,
        }
    }

    /// Which of this node's key expressions the link's peer is told, which `peer_is_router` says it
    /// announced itself as. Under `shared` no message names a key by an id outside the dictionary, so
    /// a peer that announced it is told the keys outside it alone, and one that announced none is
    /// told none as the node declares it: an entry of the dictionary it is told as a message first
    /// names a key by it ([`Self::owes_entry`]). A router, a peer that announced another dictionary
    /// and the other forms are told every key, as upstream declares. Under `shared` over a link that may
    /// lose a declaration no peer is told any, since no message there stands on one
    /// (`Self::goes_whole`).
    #[cfg(feature = "shared-key-ids")]
    pub fn keys_told(&self, peer_is_router: bool) -> KeysTold {
        if !self.stated_shared() {
            return KeysTold::Every;
        }
        match self.peer.said() {
            _ if self.loses => KeysTold::None,
            _ if peer_is_router => KeysTold::Every,
            Said::Unheard | Said::Silent => KeysTold::None,
            Said::Same => KeysTold::Outside,
            Said::Other => KeysTold::Every,
        }
    }

    /// Whether the link is stated `shared` and holds the dictionary.
    #[cfg(feature = "shared-key-ids")]
    fn stated_shared(&self) -> bool {
        self.ids.is_some() && self.form.in_build() == KeyWireForm::Shared
    }

    /// Whether a link that keeps this node's declarations itself withholds the one of `key` as
    /// `id`, to a peer that `peer_is_router` says it announced itself as: a key of the dictionary the
    /// peer announced. What goes over such a link may name a key by any id declared on it
    /// ([`crate::session_actions::SessionLinkActions::with_outbound_key`]), so a peer that holds no
    /// such entry is told each. A second declaration of a key the dictionary holds stands under an
    /// id of the node's, and is one outside it.
    #[cfg(feature = "shared-key-ids")]
    pub fn withholds_declaration(&self, id: ExprId, key: &str, peer_is_router: bool) -> bool {
        self.withholds(peer_is_router, |ids| ids.key_of(id) == Some(key))
    }

    /// Whether the retraction of this node's declaration `id` is withheld from the link: its
    /// declaration was ([`Self::withholds_declaration`]), which the id alone says, as a node
    /// declares no key but the dictionary's under an id of the dictionary
    /// ([`crate::session_tables::SessionTables::hold_shared_key_ids`]).
    #[cfg(feature = "shared-key-ids")]
    pub fn withholds_retraction(&self, id: ExprId, peer_is_router: bool) -> bool {
        self.withholds(peer_is_router, |ids| ids.reserves(id))
    }

    /// Whether the peer announced the dictionary the link names keys by, and `in_dictionary` says it
    /// names the key.
    #[cfg(feature = "shared-key-ids")]
    fn withholds(&self, peer_is_router: bool, in_dictionary: impl FnOnce(&KeyIds) -> bool) -> bool {
        let peer = self.peer.word();
        let named = self.names_by_ids_to(peer, peer_is_router);
        peer.said() == Said::Same && named.is_some_and(in_dictionary)
    }

    /// The dictionary, where the link names keys by its ids to a peer that `peer_is_router` says
    /// it announced itself as: under `shared`, to a peer that is no router.
    #[cfg(feature = "shared-key-ids")]
    pub(crate) fn names_by_ids(&self, peer_is_router: bool) -> Option<&KeyIds> {
        self.names_by_ids_to(self.peer.word(), peer_is_router)
    }

    /// [`Self::names_by_ids`] of a peer whose word is `peer`.
    #[cfg(feature = "shared-key-ids")]
    #[inline]
    fn names_by_ids_to(&self, peer: PeerWord, peer_is_router: bool) -> Option<&KeyIds> {
        let names = self.naming_to(peer) == KeyNaming(KeyWireForm::Shared) && !peer_is_router;
        let holds = !self.loses || peer.holds();
        self.ids.as_ref().filter(|_| names && holds)
    }

    /// Whether every key goes whole to the peer: under `shared`, over a link that may lose the
    /// declaration an id would stand on, which leaves the id unknown to the peer for as long as the
    /// link lasts. A peer that holds the dictionary the link names keys by ([`Self::holds`]) reads its
    /// ids with no declaration, and is named keys by them there too.
    #[cfg(feature = "shared-key-ids")]
    fn goes_whole(&self, peer_is_router: bool) -> bool {
        self.loses && self.stated_shared() && self.names_by_ids(peer_is_router).is_none()
    }

    /// A link of the session may lose what it carries where `loses`, as a datagram's does: said of
    /// each link its peer opened, and kept past the going of one of several.
    #[cfg(all(feature = "shared-key-ids", any(feature = "codec-init-body", test)))]
    pub(crate) fn note_loses(&mut self, loses: bool) {
        self.loses |= loses;
    }

    /// Whether the peer has shown that it holds the dictionary the link names keys by: it announced it,
    /// named a key by a number of it that it declared no key by ([`Self::hear_number`]), or is one
    /// the deployment states to hold it ([`Self::state_holder`]) and said nothing against that. What
    /// the link is sent and how what it brings is read ask this alone.
    #[cfg(feature = "shared-key-ids")]
    fn holds(&self) -> bool {
        self.peer.holds()
    }

    /// Whether an id the peer declared no key by is read in the dictionary in a message of any kind,
    /// whatever form the link names keys in: where the peer holds the same one (`Self::holds`), or may
    /// ([`Self::may_hold`]) over a link that loses nothing and brought every number of the peer's
    /// (`Self::miss`), and so the declaration of each of its own. A peer that announced another, or declared a key of its own against it,
    /// numbers its own keys, from 1 as every dictionary may, and such an id is none of the dictionary's.
    #[cfg(feature = "shared-key-ids")]
    pub fn reads_by_ids(&self) -> bool {
        self.holds() || (self.may_hold() && !self.loses && self.peer.is_whole())
    }

    /// Which ids of the peer's messages, that no declaration names, are read in the dictionary: every
    /// one where the peer holds it (`Self::holds`) or may over a link that loses nothing, while no number
    /// of the peer's was left out there; those of what
    /// it declares alone where it may over any other, while the link lost nothing of it or the deployment
    /// vouches for it ([`Self::vouches`]); and those of this node's own space
    /// whatever the peer numbers its keys: it answers by the ids it was declared
    /// ([`Self::owes_entry`]).
    #[cfg(feature = "shared-key-ids")]
    pub fn dictionary_read(&self) -> crate::driver_loop::DictionaryRead {
        use crate::driver_loop::DictionaryRead;
        match self.ids {
            None => DictionaryRead::Unread,
            Some(_) if self.holds() => DictionaryRead::Every,
            Some(_) if self.reads_by_ids() => DictionaryRead::Vouched,
            Some(_) if self.vouches() || self.reads_while_whole() => DictionaryRead::Said,
            Some(_) => DictionaryRead::Ours,
        }
    }

    /// Take the peer's declaration of a subscriber on `key`, named whole: whether the peer is known
    /// from this one on to number keys of its own, as it was taken to hold the dictionary on another's
    /// word than its own (`Self::is_taken_to_hold`) over a link that may lose a declaration and the
    /// dictionary names the key. A node of the dictionary
    /// that never announces it names each of its keys by its id there, and a peer that numbers its own
    /// may have lost the declaration that would have said so ([`Self::hear_key_declared`]). Such a key is
    /// weighed against the deployment's word alone ([`Self::is_vouched_for`]): where a number is read as the
    /// link lost nothing, its declaration would have been heard.
    #[cfg(feature = "shared-key-ids")]
    pub fn hear_key_whole(&mut self, key: &str) -> bool {
        let against = self.loses
            && self.is_vouched_for()
            && self.is_taken_to_hold()
            && self
                .ids
                .as_ref()
                .is_some_and(|ids| ids.id_of(key).is_some());
        if against {
            self.peer.hears(Evidence::Declared);
        }
        against
    }

    /// Whether the peer may hold the dictionary, for all it said: it announced none and said nothing that
    /// shows whether it holds this one. A peer that does not announce its dictionary, another library's
    /// or an earlier build's, is known by nothing else. The form of the link has no part in it: it says how this
    /// node names what it sends.
    #[cfg(feature = "shared-key-ids")]
    pub fn may_hold(&self) -> bool {
        self.ids.is_some()
            && self.peer.said() == Said::Silent
            && self.peer.shown() == Shown::Unknown
    }

    /// Whether the dictionary is taken to be the peer's on the deployment's word: it may hold it
    /// ([`Self::may_hold`]), and the link is stated `shared`.
    #[cfg(feature = "shared-key-ids")]
    pub fn vouches(&self) -> bool {
        self.stated_shared() && self.may_hold()
    }

    /// Whether a number of the peer's is read in the dictionary only while the link lost nothing the peer
    /// sent reliably (`Self::miss`): it may hold the dictionary, on nobody's word, and what was lost may
    /// have declared the number.
    #[cfg(feature = "shared-key-ids")]
    pub fn reads_while_whole(&self) -> bool {
        self.may_hold() && !self.stated_shared() && self.peer.is_whole()
    }

    /// Whether the deployment said, by the link's form or by the peer's zid, that the peer holds the
    /// dictionary: the log is told of a peer that shows otherwise.
    #[cfg(feature = "shared-key-ids")]
    pub(crate) fn is_vouched_for(&self) -> bool {
        self.stated_shared() || self.is_stated_holder()
    }

    /// Whether what the peer declares may still show that it holds no dictionary: it announced none,
    /// and is read by this one as one that may hold it, or on the word of the deployment or of a number
    /// it used.
    #[cfg(feature = "shared-key-ids")]
    fn is_taken_to_hold(&self) -> bool {
        self.may_hold() || (self.peer.said() == Said::Silent && self.holds() && self.ids.is_some())
    }

    /// Take a message in which the peer named its key by `id`, a number of its own space it was not
    /// heard to declare a key by, on the link's reliable channel or not (`reliable`), of a peer that
    /// numbers a channel for each priority or not (`bands`): whether the peer has shown by it that it
    /// holds the dictionary, which it may ([`Self::may_hold`]) and which names a key by `id`. A
    /// peer that holds none declares each number ahead of its first use, so one shows it while nothing
    /// of the channel of the declarations was missed (`Self::miss`): any over a link that loses
    /// nothing, which brings the channels in the order they were sent, and one on that channel over
    /// another.
    #[cfg(feature = "shared-key-ids")]
    pub fn hear_number(&mut self, id: ExprId, reliable: bool, bands: bool) -> bool {
        let names = self.ids.as_ref().is_some_and(|ids| ids.reserves(id));
        if !(names && self.may_hold() && (!self.loses || (reliable && !bands))) {
            return false;
        }
        self.peer.hears(Evidence::Numbered);
        self.holds()
    }

    /// A number of the peer's reliable channel is missing, a declaration it may be, whatever the link
    /// carries: a stream loses none, and its peer may yet have given up a message it had numbered. Over a
    /// stream it says nothing against the word of a deployment that vouches for the peer, whose numbers
    /// are read there all the same. Whether the peer's numbers are read in the dictionary no more by it
    /// ([`Self::reads_while_whole`]).
    #[cfg(all(
        feature = "shared-key-ids",
        feature = "codec-frame",
        any(test, all(feature = "storage-profile", feature = "session-unicast"))
    ))]
    pub(crate) fn miss(&mut self) -> bool {
        let read = self.reads_while_whole();
        if self.loses || !self.stated_shared() {
            self.peer.missed();
        }
        read
    }

    /// The deployment states that the peer, whose node the handshake named, holds the dictionary, or
    /// states nothing of it (`stated`). Whether the link's log is to say that the peer announced another
    /// one, which stands against the statement: that of a link stated `shared` said so as it was
    /// announced ([`Self::admit_peer_ids`]).
    #[cfg(feature = "group-key-form")]
    pub fn state_holder(&mut self, stated: bool) -> bool {
        if stated && self.ids.is_some() {
            self.peer.states();
        } else {
            self.peer.states_nothing();
        }
        self.peer.is_stated()
            && self.peer.said() == Said::Other
            && self.form.in_build() != KeyWireForm::Shared
    }

    /// Whether the deployment states that the peer holds the dictionary.
    #[cfg(feature = "shared-key-ids")]
    pub fn is_stated_holder(&self) -> bool {
        self.peer.is_stated()
    }

    /// Take the peer's declaration of `key` under `id`: whether the peer is known from this one on
    /// to number keys of its own, as it was taken to hold the dictionary on another's word than its
    /// own (`Self::is_taken_to_hold`) and the dictionary names another key by `id`.
    #[cfg(feature = "shared-key-ids")]
    pub fn hear_key_declared(&mut self, id: ExprId, key: &str) -> bool {
        let against = self.is_taken_to_hold()
            && self
                .ids
                .as_ref()
                .is_some_and(|ids| ids.names_another(id, key));
        if against {
            self.peer.hears(Evidence::Declared);
        }
        against
    }

    /// Take the peer's announcement of its dictionary off an Init of its: `digest`, `None` for an
    /// Init that announced none. The last Init's stands, but that one of none unsays nothing the
    /// peer's declarations told ([`Self::hear_key_declared`]); what a number showed
    /// ([`Self::hear_number`]) ends with the link it came over. Whether the peer of a link stated `shared`
    /// is known from this one on to hold another dictionary: what the link's log says once.
    #[cfg(feature = "shared-key-ids")]
    pub fn admit_peer_ids(&mut self, digest: Option<u64>) -> bool {
        let own = self.ids.as_ref().and_then(KeyIds::digest);
        let said = match (own, digest) {
            (Some(own), Some(peer)) if own == peer => Said::Same,
            (Some(_), Some(_)) => Said::Other,
            _ => Said::Silent,
        };
        let known = self.peer.said();
        self.peer.opens(said);
        self.form.in_build() == KeyWireForm::Shared && said == Said::Other && known != Said::Other
    }

    /// This, its peer having announced the same dictionary.
    #[cfg(all(test, feature = "shared-key-ids"))]
    pub(crate) fn agreed(mut self) -> Self {
        let own = self.ids.as_ref().and_then(KeyIds::digest);
        let _ = self.admit_peer_ids(own);
        self
    }

    /// The dictionary, when the link holds one.
    #[cfg(feature = "shared-key-ids")]
    pub fn ids(&self) -> Option<&KeyIds> {
        self.ids.as_ref()
    }

    /// How the link names keys now: by the form it was stated, but for `shared` `declared` once the peer
    /// announced another dictionary, and `literal` where the link may lose the declarations it would
    /// stand on (`Self::goes_whole`). A peer known to number keys of its own
    /// (`Self::hear_key_declared`) is named keys by the entries it was told (`Self::owes_entry`).
    pub fn naming(&self) -> KeyNaming {
        #[cfg(feature = "shared-key-ids")]
        {
            self.naming_to(self.peer.word())
        }
        #[cfg(not(feature = "shared-key-ids"))]
        {
            KeyNaming::of(self.form)
        }
    }

    /// [`Self::naming`] to a peer whose word is `peer`.
    #[cfg(feature = "shared-key-ids")]
    #[inline]
    fn naming_to(&self, peer: PeerWord) -> KeyNaming {
        let stated = KeyNaming::of(self.form);
        if stated != KeyNaming(KeyWireForm::Shared) {
            return stated;
        }
        match peer.said() {
            Said::Unheard | Said::Silent | Said::Same => stated,
            Said::Other if self.loses => KeyNaming(KeyWireForm::Literal),
            Said::Other => KeyNaming(KeyWireForm::Declared),
        }
    }

    /// Whether the link's peer, which `peer_is_router` says it announced itself as, is to be declared
    /// the dictionary's entry `id` before a message names a key by it: under `shared` a peer that
    /// announced no dictionary and has not shown that it holds this one (`Self::holds`), which may
    /// hold none and refuses an id it was not declared, until it was told that entry on this link
    /// (`Self::told_entry`).
    #[cfg(feature = "shared-key-ids")]
    pub fn owes_entry(&self, id: ExprId, peer_is_router: bool) -> bool {
        let peer = self.peer.word();
        peer.said() == Said::Silent
            && !peer.holds()
            && self
                .names_by_ids_to(peer, peer_is_router)
                .and_then(|ids| ids.place_of(id))
                .is_some_and(|place| !self.told.holds(place))
    }

    /// [`Self::owes_entry`] of the entry a message names its key by as `wire` says, of a key the
    /// session names whole by the id `named`, 0 where it names it by none.
    #[cfg(all(
        feature = "shared-key-ids",
        any(
            all(test, feature = "declare-keyexpr"),
            all(feature = "storage-profile", feature = "session-unicast")
        )
    ))]
    pub(crate) fn owed_first(
        &self,
        wire: KeyWire<'_>,
        named: ExprId,
        peer_is_router: bool,
    ) -> Option<ExprId> {
        let id = match wire {
            KeyWire::Shared { id, .. } => id,
            KeyWire::Declared => named,
            KeyWire::Literal => return None,
        };
        self.owes_entry(id, peer_is_router).then_some(id)
    }

    /// The link sent its peer the declaration of the dictionary's entry `id`.
    #[cfg(all(
        feature = "shared-key-ids",
        feature = "declare-keyexpr",
        any(test, all(feature = "storage-profile", feature = "session-unicast"))
    ))]
    pub(crate) fn told_entry(&mut self, id: ExprId) {
        if let Some(place) = self.ids.as_ref().and_then(|ids| ids.place_of(id)) {
            self.told.note(place);
        }
    }

    /// The link is let go of: the peer of the next one was told no entry yet, and the next one says
    /// itself whether it loses.
    #[cfg(all(feature = "shared-key-ids", feature = "session-reconnect"))]
    pub(crate) fn reopened(&mut self) {
        self.loses = false;
        self.told = ToldEntries::NONE;
    }

    /// How the link names `key` to its peer, which `peer_is_router` says it announced itself as.
    /// With no dictionary the shared form cannot be the link's (its open refused it), so the
    /// answer is the literal or the declared form.
    pub fn key_wire<'k>(&self, key: &'k str, peer_is_router: bool) -> KeyWire<'k> {
        self.key_wire_under(key, 0, peer_is_router)
    }

    /// [`Self::key_wire`] of a key the session names whole by the id `named`, 0 where it names it
    /// by none.
    pub fn key_wire_under<'k>(
        &self,
        key: &'k str,
        named: ExprId,
        peer_is_router: bool,
    ) -> KeyWire<'k> {
        // Told its declarations at their first use, the link names a key outside one whole, as
        // `on-use` does.
        #[cfg(feature = "keyexpr-declare-on-interest")]
        if self.asked.is_some() {
            return KeyWire::Literal;
        }
        #[cfg(feature = "shared-key-ids")]
        if let Some(ids) = self.ids.as_ref() {
            if self.goes_whole(peer_is_router) {
                return KeyWire::Literal;
            }
            return key_wire(self.naming(), ids, key, named, peer_is_router);
        }
        #[cfg(not(feature = "shared-key-ids"))]
        let _ = (key, named, peer_is_router);
        match self.naming() {
            // A key `on-use` names outside a first use (a token, a get, an Interest) goes whole.
            KeyNaming(KeyWireForm::Literal | KeyWireForm::OnUse) => KeyWire::Literal,
            _ => KeyWire::Declared,
        }
    }

    /// Whether the link declares a key expression of this node only before the first message
    /// that names a key by it: `on-use`, and a link of the `declared` form under
    /// `south-on-interest` ([`Self::on_interest`]).
    #[cfg(feature = "keyexpr-declare-on-use")]
    pub fn declares_on_use(&self) -> bool {
        #[cfg(feature = "keyexpr-declare-on-interest")]
        if self.asked.is_some() {
            return true;
        }
        self.naming() == KeyNaming(KeyWireForm::OnUse)
    }

    /// Keep the key form of the request `rid` that arrived as `(id, suffix)` with the mapping bit
    /// `sender_mapping`, when a reply to it may mirror it: the link's form is `shared`, the peer
    /// is no router and the id is one of the dictionary's, in this node's space or in that of a
    /// peer whose ids are read in the dictionary. The oldest kept gives way once the
    /// link keeps as many as it was made with ([`Self::new`]).
    #[cfg(feature = "shared-key-ids")]
    pub fn note_request(
        &mut self,
        rid: crate::wire_id::RequestId,
        id: ExprId,
        suffix: Option<&str>,
        sender_mapping: bool,
        peer_is_router: bool,
    ) {
        let named = self.names_by_ids(peer_is_router);
        let of_dictionary = !sender_mapping || self.reads_by_ids();
        if !of_dictionary || !named.is_some_and(|ids| ids.reserves(id)) {
            return;
        }
        self.forget_request(rid);
        if self.noted >= self.noted_requests {
            self.let_go_of(0);
        }
        if let Some(row) = self.requests.get_mut(usize::from(self.noted)) {
            *row = NotedRequest {
                rid,
                id,
                form: NotedRequest::mark(suffix.unwrap_or("")) | u16::from(sender_mapping),
            };
            self.noted = self.noted.saturating_add(1);
        }
    }

    /// The queries kept, the oldest first.
    #[cfg(feature = "shared-key-ids")]
    fn kept(&self) -> &[NotedRequest] {
        self.requests.get(..usize::from(self.noted)).unwrap_or(&[])
    }

    /// Let go of the query kept at `at`: those kept after it move up, so the oldest stays first.
    #[cfg(feature = "shared-key-ids")]
    fn let_go_of(&mut self, at: usize) {
        let kept = usize::from(self.noted);
        if let Some(from) = self
            .requests
            .get_mut(at..kept)
            .filter(|from| !from.is_empty())
        {
            from.rotate_left(1);
            self.noted = self.noted.saturating_sub(1);
        }
    }

    /// How a reply on `reply` to the request `rid` names its key: mirrored ([`reply_key`]) when
    /// the request was kept and `reply` is the key it named, the dictionary's entry followed by
    /// its rest; the literal otherwise.
    #[cfg(feature = "shared-key-ids")]
    pub fn reply_key<'r>(&self, rid: crate::wire_id::RequestId, reply: &'r str) -> ReplyKey<'r> {
        let Some(ids) = self.ids.as_ref() else {
            return ReplyKey::Literal;
        };
        let Some(noted) = self.kept().iter().find(|kept| kept.rid == rid) else {
            return ReplyKey::Literal;
        };
        let rest = ids
            .key_of(noted.id)
            .and_then(|base| reply.strip_prefix(base))
            .filter(|rest| NotedRequest::mark(rest) == noted.form & !1);
        let Some(rest) = rest else {
            return ReplyKey::Literal;
        };
        let request = RequestKey {
            id: noted.id,
            suffix: Some(rest),
            sender_mapping: noted.form & 1 != 0,
        };
        reply_key(self.naming(), request, reply, reply)
    }

    /// The request `rid` is ended: its key form is not kept any more.
    #[cfg(feature = "shared-key-ids")]
    pub fn forget_request(&mut self, rid: crate::wire_id::RequestId) {
        if let Some(at) = self.kept().iter().position(|kept| kept.rid == rid) {
            self.let_go_of(at);
        }
    }
}

// The bytes a VLE takes on the wire: the codec crate's one count.
#[cfg(feature = "shared-key-ids")]
use wz_codecs::vle::zint_len as vle_len;

/// The bytes of a wireexpr that names `key` as the literal: id 0, the length, the text.
#[cfg(feature = "shared-key-ids")]
fn literal_cost(key: &str) -> usize {
    vle_len(0)
        .saturating_add(vle_len(key.len() as u64))
        .saturating_add(key.len())
}

/// The bytes of a wireexpr that names `id`, and `rest` after it when there is one.
#[cfg(feature = "shared-key-ids")]
fn id_cost(id: ExprId, rest: Option<&str>) -> usize {
    vle_len(u64::from(id)).saturating_add(rest.map_or(0, |rest| {
        vle_len(rest.len() as u64).saturating_add(rest.len())
    }))
}

/// The endpoints the tests' config dials, by where it lists them: the one the tests state a form
/// for, and one they state none for.
#[cfg(test)]
const ROWS: [(EndpointAt, &str); 2] = [
    (AT_STATED, "tcp/192.0.2.7:7447"),
    (AT_UNSTATED, "tcp/192.0.2.8:7447"),
];
#[cfg(test)]
const AT_STATED: EndpointAt = EndpointAt::Dial(0);
#[cfg(test)]
const AT_UNSTATED: EndpointAt = EndpointAt::Dial(1);

#[cfg(all(test, feature = "shared-key-ids"))]
mod tests {
    use super::*;
    use alloc::string::ToString;
    use alloc::vec;

    /// A list keeps each value once, ascending, whatever order they come in. Turned red by a value
    /// put anywhere but at its place, or one put twice.
    #[test]
    fn a_list_takes_each_value_once_at_its_place() {
        let mut list = Vec::new();
        let taken: Vec<bool> = [3, 1, 3, 9, 2, 1]
            .into_iter()
            .map(|value| placed(&mut list, value).expect("the heap has room"))
            .collect();
        assert_eq!(list, [1, 2, 3, 9]);
        assert_eq!(taken, [true, true, false, true, true, false]);
    }

    /// Each entry is read at its place, the one its id is found at, and none past the last; another
    /// holder reads the same entries at the same places. Turned red by a place that names another
    /// entry than the id it was asked for.
    #[test]
    fn an_entry_is_read_at_the_place_its_id_is_found_at() {
        let ids = KeyIds::new([(9, "lab/a"), (3, "lab/e"), (5, "lab/c")]).expect("valid");
        let other = ids.clone();
        for held in [&ids, &other] {
            let read: Vec<_> = (0..4).map(|at| held.entry_at(at)).collect();
            assert_eq!(
                read,
                [
                    Some((3, "lab/e")),
                    Some((5, "lab/c")),
                    Some((9, "lab/a")),
                    None
                ]
            );
            assert_eq!(
                [3, 5, 9, 4].map(|id| held.place_of(id)),
                [Some(0), Some(1), Some(2), None]
            );
        }
        assert_eq!(ids.entry_at(u16::MAX), None, "the place of none");
    }

    /// A dictionary answers both ways whatever order its entries come in: every order of five, whose
    /// orders by id and by key differ. Turned red by an entry put at another's place in either
    /// order, or places not moved past one put among them.
    #[test]
    fn every_order_of_the_entries_makes_the_one_dictionary() {
        let entries = [
            (9, "lab/a"),
            (3, "lab/e"),
            (12, "lab/b"),
            (5, "lab/d"),
            (4, "lab/c/x"),
        ];
        let mut orders: Vec<Vec<(ExprId, &str)>> = vec![Vec::new()];
        for entry in entries {
            orders = orders
                .into_iter()
                .flat_map(|order| {
                    (0..=order.len()).map(move |at| {
                        let mut order = order.clone();
                        order.insert(at, entry);
                        order
                    })
                })
                .collect();
        }
        assert_eq!(orders.len(), 120, "every order");
        for order in orders {
            let ids = KeyIds::new(order.iter().copied()).expect("a dictionary");
            assert_eq!(
                ids.iter().collect::<Vec<_>>(),
                [
                    (3, "lab/e"),
                    (4, "lab/c/x"),
                    (5, "lab/d"),
                    (9, "lab/a"),
                    (12, "lab/b"),
                ],
                "{order:?}"
            );
            for (id, key) in entries {
                assert_eq!(ids.id_of(key), Some(id), "{order:?}");
            }
        }
    }

    /// A synthetic dictionary: a pattern, a key that is a prefix of others, and a key below it.
    fn dictionary() -> KeyIds {
        KeyIds::new([(17, "lab/*/beta"), (9, "lab/rig"), (3, "lab/rig/alpha")])
            .expect("a valid dictionary")
    }

    /// A key the sender names by the dictionary's id for it goes by that name, to a peer that is no
    /// router as to one; an id of the sender's own, and none at all, answer what the text does; and
    /// the literal form names it whole whatever the id. The CONTROL is the text, which the
    /// dictionary names by that same id. Turned red by `key_wire` looking a key of the dictionary up
    /// by its text again, or taking an id of the sender's own for the dictionary's.
    #[test]
    fn a_key_named_by_the_dictionarys_id_keeps_that_name() {
        let ids = dictionary();
        let key = "lab/rig/alpha";
        let by_text = ids.shared_wire(key);
        let named_3 = KeyWire::Shared {
            id: 3,
            suffix: None,
        };
        assert_eq!(by_text, named_3, "CONTROL");
        for to_router in [false, true] {
            assert_eq!(
                key_wire(KeyNaming(KeyWireForm::Shared), &ids, key, 3, to_router),
                KeyWire::Declared,
                "{to_router}"
            );
        }
        for named in [0, 4] {
            assert_eq!(
                key_wire(KeyNaming(KeyWireForm::Shared), &ids, key, named, false),
                by_text,
                "{named}"
            );
        }
        assert_eq!(
            key_wire(KeyNaming(KeyWireForm::Shared), &ids, "lab/other", 4, false),
            KeyWire::Literal
        );
        assert_eq!(
            key_wire(KeyNaming(KeyWireForm::Literal), &ids, key, 3, false),
            KeyWire::Literal
        );
    }

    #[test]
    fn an_id_reads_as_its_key_and_a_key_as_its_id() {
        let ids = dictionary();
        assert_eq!(ids.len(), 3);
        assert_eq!(ids.key_of(3), Some("lab/rig/alpha"));
        assert_eq!(ids.key_of(9), Some("lab/rig"));
        assert_eq!(ids.key_of(17), Some("lab/*/beta"));
        assert_eq!(ids.key_of(4), None, "an id no entry names");
        assert_eq!(ids.id_of("lab/rig"), Some(9));
        assert_eq!(ids.id_of("lab/*/beta"), Some(17));
        assert_eq!(
            ids.id_of("lab/rig/"),
            None,
            "a key is in the dictionary when its text is"
        );
    }

    #[test]
    fn a_dictionary_is_refused_for_each_fault_by_name() {
        assert_eq!(
            KeyIds::new([(1, "lab/a"), (0, "lab/b")]),
            Err(KeyIdsRefused::ZeroId { at: 1 })
        );
        assert_eq!(
            KeyIds::new([(5, "lab/a"), (5, "lab/b")]),
            Err(KeyIdsRefused::DuplicateId { id: 5 })
        );
        assert_eq!(
            KeyIds::new([(5, "lab/a"), (6, "lab/a")]),
            Err(KeyIdsRefused::DuplicateKey {
                key: "lab/a".to_string()
            })
        );
        assert!(matches!(
            KeyIds::new([(5, "lab/a"), (6, "lab//b")]),
            Err(KeyIdsRefused::NotAKeyExpr { at: 1, .. })
        ));
        assert!(matches!(
            KeyIds::new([(5, "lab/**/*")]),
            Err(KeyIdsRefused::NotAKeyExpr { at: 0, .. }),
        ));
    }

    /// A key as long as a message can state is taken, and a longer one is refused by its length.
    /// Turned red by a length kept short of the key's.
    #[test]
    fn a_key_longer_than_a_message_can_state_is_refused_by_its_length() {
        let longest = "a".repeat(usize::from(u16::MAX));
        let ids = KeyIds::new([(9, longest.as_str()), (3, "lab/b")]).expect("as long as it may be");
        assert_eq!(ids.key_of(9), Some(longest.as_str()));
        // Two bytes more, so what is left past `u16::MAX` names a key too.
        let longer = longest + "aa";
        assert_eq!(
            KeyIds::new([(3, "lab/b"), (9, longer.as_str())]),
            Err(KeyIdsRefused::KeyTooLong {
                at: 1,
                bytes: longer.len()
            })
        );
    }

    /// The three kinds of source the builds hand `new` (an array, the C door's vector of pairs, and
    /// a document reader's map over its triples) give one dictionary, and a refusal names the
    /// entry's place in the source whatever its kind.
    #[test]
    fn every_kind_of_source_gives_the_same_dictionary() {
        let pairs: Vec<(ExprId, &str)> =
            vec![(17, "lab/*/beta"), (9, "lab/rig"), (3, "lab/rig/alpha")];
        let triples: Vec<(usize, ExprId, &str)> = vec![
            (4, 17, "lab/*/beta"),
            (7, 9, "lab/rig"),
            (9, 3, "lab/rig/alpha"),
        ];
        let from_array = dictionary();
        let from_pairs = KeyIds::new(pairs).expect("a valid dictionary");
        let from_triples =
            KeyIds::new(triples.iter().map(|&(_, id, key)| (id, key))).expect("a valid dictionary");
        assert_eq!(from_pairs, from_array);
        assert_eq!(from_triples, from_array);
        assert_eq!(
            from_triples.iter().collect::<Vec<_>>(),
            vec![(3, "lab/rig/alpha"), (9, "lab/rig"), (17, "lab/*/beta")],
            "ascending by id whatever order the source gave"
        );
        assert_eq!(from_triples.id_of("lab/rig/alpha"), Some(3));

        let refused: Vec<(ExprId, &str)> = vec![(5, "lab/a"), (6, "lab/b"), (0, "lab/c")];
        assert_eq!(
            KeyIds::new(refused.iter().copied()),
            Err(KeyIdsRefused::ZeroId { at: 2 })
        );
        assert_eq!(KeyIds::new(refused), Err(KeyIdsRefused::ZeroId { at: 2 }));
    }

    #[test]
    fn a_dictionary_over_the_quota_a_session_holds_is_refused_and_one_at_it_is_not() {
        let three = KeyIds::new([(1, "lab/a"), (2, "lab/b"), (3, "lab/c")]).expect("valid");
        assert_eq!(
            three.within(Quota::at_most(2)),
            Err(KeyIdsRefused::TooMany {
                stated: 3,
                limit: 2
            })
        );
        assert_eq!(
            three.within(Quota::at_most(3)),
            Ok(()),
            "CONTROL: as many entries as the quota is not too many"
        );
        assert_eq!(three.within(Quota::UNBOUNDED), Ok(()));
    }

    /// With the build's key table, a dictionary agrees with it and does not read it: an entry of
    /// the table given again is taken, one that names a listed id under another key or a listed
    /// key under another id is refused by name, and an id or a key only the table holds is not
    /// the dictionary's, so a link that names keys by the dictionary never names one by the table
    /// to a peer that did not announce it. Turned red by a dictionary that reads the table, or
    /// takes an entry that contradicts it.
    #[cfg(feature = "static-key-ids")]
    #[test]
    fn a_dictionary_agrees_with_the_builds_table_and_does_not_read_it() {
        // `static_key_ids/fixture.json`, the build's table in the crate's tests.
        let ids = KeyIds::new([(60_995, "built/rig/alpha"), (5, "lab/a")]).expect("agrees");
        assert_eq!(ids.len(), 2, "the dictionary's own entries");
        assert_eq!(ids.key_of(60_995), Some("built/rig/alpha"));
        assert_eq!(ids.key_of(5), Some("lab/a"));
        let none = KeyIds::new([] as [(ExprId, &str); 0]).expect("no entry");
        for dictionary in [&ids, &none] {
            assert_eq!(dictionary.key_of(60_996), None, "the table's alone");
            assert_eq!(dictionary.id_of("built/rig"), None, "the table's alone");
        }
        assert_eq!(
            KeyIds::new([(60_995, "lab/a")]),
            Err(KeyIdsRefused::DuplicateId { id: 60_995 })
        );
        assert_eq!(
            KeyIds::new([(7, "built/rig")]),
            Err(KeyIdsRefused::DuplicateKey {
                key: "built/rig".to_string()
            })
        );
    }

    #[test]
    fn a_node_declares_under_no_id_of_the_dictionary() {
        let ids = KeyIds::new([(1, "lab/a"), (2, "lab/b"), (4, "lab/c")]).expect("valid");
        assert_eq!(ids.next_free_id(1), Some(3));
        assert_eq!(ids.next_free_id(3), Some(3));
        assert_eq!(ids.next_free_id(4), Some(5));
        assert_eq!(ids.next_free_id(0), None, "a spent counter stays spent");
        let top = KeyIds::new([(u16::MAX, "lab/top")]).expect("valid");
        assert_eq!(
            top.next_free_id(u16::MAX),
            None,
            "no id is left past the last"
        );
        assert_eq!(top.next_free_id(u16::MAX - 1), Some(u16::MAX - 1));
        // The answer is the one each id asked in its turn gives.
        for from in 1..=6 {
            assert_eq!(
                ids.next_free_id(from),
                (from..=u16::MAX).find(|id| !ids.reserves(*id)),
                "from {from}"
            );
        }
    }

    #[test]
    fn a_key_the_dictionary_holds_goes_as_its_id_alone() {
        assert_eq!(
            dictionary().shared_wire("lab/rig/alpha"),
            KeyWire::Shared {
                id: 3,
                suffix: None
            }
        );
    }

    #[test]
    fn a_key_below_an_entry_goes_as_the_longest_entrys_id_and_the_rest() {
        let ids = KeyIds::new([(2, "lab"), (9, "lab/rig")]).expect("valid");
        assert_eq!(
            ids.shared_wire("lab/rig/gamma/x"),
            KeyWire::Shared {
                id: 9,
                suffix: Some("/gamma/x")
            }
        );
        assert_eq!(
            ids.shared_wire("lab/other"),
            KeyWire::Shared {
                id: 2,
                suffix: Some("/other")
            }
        );
    }

    #[test]
    fn an_entry_covers_a_prefix_only_up_to_a_chunk_boundary() {
        assert_eq!(
            dictionary().shared_wire("lab/rigger/x"),
            KeyWire::Literal,
            "`lab/rig` is not a chunk of `lab/rigger`"
        );
    }

    #[test]
    fn a_wildcard_key_goes_by_id_only_as_an_exact_entry() {
        let ids = dictionary();
        assert_eq!(
            ids.shared_wire("lab/*/beta"),
            KeyWire::Shared {
                id: 17,
                suffix: None
            }
        );
        assert_eq!(
            ids.shared_wire("lab/rig/*"),
            KeyWire::Literal,
            "a pattern is not cut into `lab/rig` and `/*`"
        );
        assert_eq!(ids.shared_wire("lab/rig/**"), KeyWire::Literal);
    }

    #[test]
    fn the_cheaper_of_an_id_and_the_literal_is_sent() {
        // `a/b` as the literal is 1 + 1 + 3 = 5 bytes; id 20000 takes three bytes of VLE, and
        // with the rest `/b` (1 + 2) the id form is 6.
        let wide = KeyIds::new([(20000, "a")]).expect("valid");
        assert_eq!(wide.shared_wire("a/b"), KeyWire::Literal);
        // Id 5 takes one byte: 1 + 1 + 2 = 4, cheaper than 5.
        let narrow = KeyIds::new([(5, "a")]).expect("valid");
        assert_eq!(
            narrow.shared_wire("a/b"),
            KeyWire::Shared {
                id: 5,
                suffix: Some("/b")
            }
        );
        // An exact entry of three bytes of id against a one-byte key's literal of three: a tie,
        // which the id takes.
        let tie = KeyIds::new([(20000, "a")]).expect("valid");
        assert_eq!(
            tie.shared_wire("a"),
            KeyWire::Shared {
                id: 20000,
                suffix: None
            }
        );
    }

    #[test]
    fn a_key_the_dictionary_does_not_cover_goes_as_the_literal() {
        assert_eq!(dictionary().shared_wire("elsewhere/x"), KeyWire::Literal);
    }

    #[test]
    fn each_value_of_the_policy_picks_its_form() {
        let ids = dictionary();
        let key = "lab/rig/alpha";
        assert_eq!(
            key_wire(KeyNaming(KeyWireForm::Declared), &ids, key, 0, false),
            KeyWire::Declared
        );
        assert_eq!(
            key_wire(KeyNaming(KeyWireForm::Literal), &ids, key, 0, false),
            KeyWire::Literal
        );
        assert_eq!(
            key_wire(KeyNaming(KeyWireForm::Shared), &ids, key, 0, false),
            KeyWire::Shared {
                id: 3,
                suffix: None
            }
        );
        assert_eq!(
            key_wire(KeyNaming(KeyWireForm::Shared), &ids, key, 0, true),
            KeyWire::Declared,
            "a router keeps the mappings it was declared"
        );
        assert_eq!(
            key_wire(KeyNaming(KeyWireForm::Literal), &ids, key, 0, true),
            KeyWire::Literal,
            "the literal reads the same at a router"
        );
    }

    #[test]
    fn only_the_shared_form_needs_a_dictionary_to_open() {
        assert_eq!(
            check_open(KeyWireForm::Shared, false),
            Err(KeyIdsRefused::SharedWithoutDictionary)
        );
        assert_eq!(check_open(KeyWireForm::Shared, true), Ok(()));
        assert_eq!(check_open(KeyWireForm::Declared, false), Ok(()));
        assert_eq!(check_open(KeyWireForm::Literal, false), Ok(()));
    }

    #[test]
    fn a_reply_on_the_querys_key_mirrors_the_request_with_the_bit_flipped() {
        let request = RequestKey {
            id: 9,
            suffix: Some("/gamma"),
            sender_mapping: true,
        };
        assert_eq!(
            reply_key(
                KeyNaming(KeyWireForm::Shared),
                request,
                "lab/rig/gamma",
                "lab/rig/gamma"
            ),
            ReplyKey::Mirrored {
                id: 9,
                suffix: Some("/gamma"),
                sender_mapping: false
            }
        );
        let receivers = RequestKey {
            sender_mapping: false,
            suffix: None,
            ..request
        };
        assert_eq!(
            reply_key(
                KeyNaming(KeyWireForm::Shared),
                receivers,
                "lab/rig",
                "lab/rig"
            ),
            ReplyKey::Mirrored {
                id: 9,
                suffix: None,
                sender_mapping: true
            }
        );
    }

    #[test]
    fn a_reply_keeps_the_literal_wherever_it_cannot_mirror() {
        let request = RequestKey {
            id: 9,
            suffix: Some("/gamma"),
            sender_mapping: true,
        };
        assert_eq!(
            reply_key(
                KeyNaming(KeyWireForm::Shared),
                request,
                "lab/rig/gamma",
                "lab/rig/delta"
            ),
            ReplyKey::Literal,
            "a reply on another key"
        );
        assert_eq!(
            reply_key(
                KeyNaming(KeyWireForm::Declared),
                request,
                "lab/rig/gamma",
                "lab/rig/gamma"
            ),
            ReplyKey::Literal,
            "upstream's form replies as wz always has"
        );
        assert_eq!(
            reply_key(
                KeyNaming(KeyWireForm::Literal),
                request,
                "lab/rig/gamma",
                "lab/rig/gamma"
            ),
            ReplyKey::Literal
        );
        let literal = RequestKey {
            id: 0,
            suffix: Some("lab/rig/gamma"),
            sender_mapping: true,
        };
        assert_eq!(
            reply_key(
                KeyNaming(KeyWireForm::Shared),
                literal,
                "lab/rig/gamma",
                "lab/rig/gamma"
            ),
            ReplyKey::Literal,
            "a literal request keeps a literal reply"
        );
    }

    #[test]
    fn a_link_takes_its_stated_form_and_every_other_the_sessions() {
        let forms = LinkKeyForms::new(
            KeyWireForm::Shared,
            &[("tcp/192.0.2.7:7447".to_string(), KeyWireForm::Literal)],
            true,
            ROWS.into_iter(),
        )
        .expect("valid forms");
        assert_eq!(forms.form_of(Some(AT_STATED)), KeyWireForm::Literal);
        assert_eq!(forms.form_of(Some(AT_UNSTATED)), KeyWireForm::Shared);
        assert_eq!(forms.form_of(None), KeyWireForm::Shared);
    }

    #[test]
    fn link_forms_are_refused_by_name() {
        assert_eq!(
            LinkKeyForms::new(
                KeyWireForm::Declared,
                &[("tcp/192.0.2.7:7447".to_string(), KeyWireForm::Shared)],
                false,
                ROWS.into_iter(),
            ),
            Err(KeyIdsRefused::SharedWithoutDictionary),
            "a link may not be shared with no dictionary either"
        );
        assert_eq!(
            LinkKeyForms::new(
                KeyWireForm::Declared,
                &[
                    ("tcp/192.0.2.7:7447".to_string(), KeyWireForm::Shared),
                    ("tcp/192.0.2.7:7447".to_string(), KeyWireForm::Literal),
                ],
                true,
                ROWS.into_iter(),
            ),
            Err(KeyIdsRefused::DuplicateLink {
                locator: "tcp/192.0.2.7:7447".to_string()
            })
        );
    }

    /// The forms judge `omit` as they judge `ask`: a session at `declared`, and one at `shared`
    /// with an endpoint stated another form, has its forms under either value, and a form refused
    /// is refused under both. Turned red by a `forms_under` that refuses `omit` where a link does
    /// not name keys by the dictionary.
    #[test]
    fn omitting_the_key_expressions_is_no_part_of_the_forms_judgement() {
        use crate::policy::LivelinessInterestKeyexprs;
        let ids = dictionary();
        let policy_of = |form: KeyWireForm, keyexprs: LivelinessInterestKeyexprs| {
            let mut policy = SessionPolicy::defaults();
            policy
                .select_key_wire_form(form)
                .expect("a host build allows every key-wire form");
            policy
                .select_liveliness_interest_keyexprs(keyexprs)
                .expect("a host build allows every value");
            policy
        };
        let at_open = |links: Vec<(String, KeyWireForm)>| KeyIdsAtOpen {
            holders: Default::default(),
            ids: Some(ids.clone()),
            links,
        };
        let endpoint = || "tcp/192.0.2.7:7447".to_string();
        for keyexprs in [
            LivelinessInterestKeyexprs::Ask,
            LivelinessInterestKeyexprs::Omit,
        ] {
            let declared = at_open(vec![])
                .forms_under(
                    &policy_of(KeyWireForm::Declared, keyexprs),
                    ROWS.into_iter(),
                )
                .expect("a session at declared has its forms");
            assert!(!declared.every_link_shared(), "{keyexprs:?}");
            let apart = at_open(vec![(endpoint(), KeyWireForm::Declared)])
                .forms_under(&policy_of(KeyWireForm::Shared, keyexprs), ROWS.into_iter())
                .expect("an endpoint stated apart has its forms");
            assert!(!apart.every_link_shared(), "{keyexprs:?}");
            assert_eq!(
                KeyIdsAtOpen::default()
                    .forms_under(&policy_of(KeyWireForm::Shared, keyexprs), ROWS.into_iter())
                    .err(),
                Some(KeyIdsRefused::SharedWithoutDictionary),
                "{keyexprs:?}: a form refused is refused under either value"
            );
        }
    }

    /// What an open asks of the statements before it hands them on is what the forms are refused
    /// for: a form with no dictionary, the session's or a link's, and a link stated twice. Turned
    /// red by a check that reads the session's form alone.
    #[test]
    fn the_check_of_an_open_refuses_what_its_forms_are_refused_for() {
        let link = |form| ("tcp/192.0.2.7:7447".to_string(), form);
        let of = |ids: Option<KeyIds>, links| KeyIdsAtOpen {
            ids,
            links,
            holders: Default::default(),
        };
        for (at_open, session, taken) in [
            (of(None, vec![]), KeyWireForm::Declared, true),
            (of(None, vec![]), KeyWireForm::Shared, false),
            (of(Some(dictionary()), vec![]), KeyWireForm::Shared, true),
            (
                of(None, vec![link(KeyWireForm::Shared)]),
                KeyWireForm::Declared,
                false,
            ),
            (
                of(
                    None,
                    vec![link(KeyWireForm::Literal), link(KeyWireForm::Literal)],
                ),
                KeyWireForm::Declared,
                false,
            ),
        ] {
            let mut policy = SessionPolicy::defaults();
            policy
                .select_key_wire_form(session)
                .expect("a host build allows every key-wire form");
            let checked = at_open.check_under(&policy);
            assert_eq!(checked.is_ok(), taken, "{at_open:?} under {session:?}");
            assert_eq!(
                checked.err(),
                at_open.forms_under(&policy, ROWS.into_iter()).err()
            );
        }
    }

    #[test]
    fn a_vle_takes_seven_bits_a_byte() {
        assert_eq!(vle_len(0), 1);
        assert_eq!(vle_len(127), 1);
        assert_eq!(vle_len(128), 2);
        assert_eq!(vle_len(16383), 2);
        assert_eq!(vle_len(16384), 3);
        assert_eq!(vle_len(u64::from(u16::MAX)), 3);
    }
}

/// The receive path's reading of an id only the dictionary holds, on both mapping bits and in the
/// resolver's heap and bounded forms (`crate::wireexpr_resolve`).
#[cfg(all(test, feature = "shared-key-ids"))]
mod resolve_tests {
    use super::*;
    use crate::codec_owned::owned_string;
    use crate::wireexpr_resolve::{
        resolve_declared_keyexpr, resolve_wireexpr_in, resolve_wireexpr_into, KeyexprBuf,
        MappingSpaces,
    };
    use alloc::string::ToString;
    use hashbrown::HashMap;
    use wz_codecs::wireexpr::WireexprOwnedVariant;
    use wz_codecs::wireexpr_local::WireexprLocalOwned;
    use wz_codecs::wireexpr_nonlocal::WireexprNonlocalOwned;

    /// `M=1`: the id is in the sender's space.
    fn sender_mapped(id: ExprId, suffix: Option<&str>) -> WireexprOwnedVariant {
        WireexprOwnedVariant::WireexprLocal(WireexprLocalOwned {
            id,
            suffix_len: suffix.map(|s| s.len() as u64).into(),
            suffix: suffix
                .map(owned_string)
                .transpose()
                .expect("suffix fits")
                .into(),
        })
    }

    /// `M=0`: the id is in the receiver's space.
    fn receiver_mapped(id: ExprId, suffix: Option<&str>) -> WireexprOwnedVariant {
        WireexprOwnedVariant::WireexprNonlocal(WireexprNonlocalOwned {
            id,
            suffix_len: suffix.map(|s| s.len() as u64).into(),
            suffix: suffix
                .map(owned_string)
                .transpose()
                .expect("suffix fits")
                .into(),
        })
    }

    fn dictionary() -> KeyIds {
        KeyIds::new([(40, "lab/rig"), (41, "lab/rig/alpha")]).expect("a valid dictionary")
    }

    #[test]
    fn an_id_only_the_dictionary_holds_resolves_on_either_bit() {
        let ids = dictionary();
        let (peer, own) = (HashMap::new(), HashMap::<ExprId, String>::new());
        let spaces = MappingSpaces::with_own(&peer, &own).with_shared(&ids);
        for body in [sender_mapped(41, None), receiver_mapped(41, None)] {
            assert_eq!(
                resolve_wireexpr_in(&body, spaces).as_deref(),
                Some("lab/rig/alpha")
            );
        }
        for body in [
            sender_mapped(40, Some("/gamma")),
            receiver_mapped(40, Some("/gamma")),
        ] {
            assert_eq!(
                resolve_wireexpr_in(&body, spaces).as_deref(),
                Some("lab/rig/gamma"),
                "an id and the rest of the key compose as a declared one does"
            );
        }
    }

    /// A member of a group that holds another list than ours, or says none where such a member is not
    /// read, names no key by a number of ours: the mark beside its tag keeps the list from being read
    /// in its space, whatever it declared, which is read under its tag as before. In our own space the
    /// number is ours and is read whoever says it back. The CONTROL is the member with no mark. Turned
    /// red by a list read past the mark (`PeerHalf::reads_dictionary`), or by a declared key looked up
    /// under the mark (`wire_id::sender_peer_key`).
    #[cfg(feature = "group-key-form")]
    #[test]
    fn a_marked_senders_number_is_read_by_no_list_but_its_own_declaration_is() {
        let ids = dictionary();
        let sender = 3;
        let mut peer = HashMap::new();
        peer.insert(
            crate::wire_id::sender_peer_key(sender, 7),
            String::from("lab/declared"),
        );
        let own = HashMap::<ExprId, String>::new();
        let read = |sender: u64, body: WireexprOwnedVariant| {
            let spaces = MappingSpaces::with_own(&peer, &own)
                .with_shared(&ids)
                .from_sender(sender);
            resolve_wireexpr_in(&body, spaces)
        };
        let marked = sender | crate::wire_id::HOLDS_NO_LIST;
        assert_eq!(
            read(sender, sender_mapped(41, None)).as_deref(),
            Some("lab/rig/alpha"),
            "CONTROL"
        );
        assert_eq!(read(marked, sender_mapped(41, None)), None);
        for sender in [sender, marked] {
            assert_eq!(
                read(sender, sender_mapped(7, None)).as_deref(),
                Some("lab/declared"),
                "what it declared"
            );
            assert_eq!(
                read(sender, receiver_mapped(41, None)).as_deref(),
                Some("lab/rig/alpha"),
                "a number of ours said back"
            );
        }
    }

    /// How a session names a key to a group by its list: by the entry, by the entry it lies below and
    /// the rest, and by an entry's number its own tables gave, and in full a key of no entry, a number
    /// of the session's own for it said to nobody. One that reads a list and names nothing by it says no
    /// digest and names no key. Turned red by a number of the session's own said as the list's
    /// (`KeyIds::reserves`), or by a digest said by a session that names keys whole.
    #[cfg(feature = "group-key-form")]
    #[test]
    fn a_group_is_named_a_key_by_the_list_only_where_an_entry_names_it() {
        use crate::declare_form::GroupKey;
        use crate::named_key::NamedKey;
        let by = |mapping_id, suffix| Some(GroupKey { mapping_id, suffix });
        let forms = |names| GroupForms {
            names,
            vouched: true,
        };
        let held = GroupList::new(dictionary(), forms(true));
        struct Held<'l>(&'l GroupList);
        impl Held<'_> {
            fn name<'k>(
                &self,
                key: &'k str,
                told: (ExprId, Option<&'k str>),
            ) -> Option<GroupKey<'k>> {
                self.0.name(key, told, true)
            }
        }
        let list = Held(&held);
        let whole = (0, None);
        assert_eq!(list.name("lab/rig/alpha", whole), by(41, None));
        assert_eq!(list.name("lab/rig/gamma", whole), by(40, Some("/gamma")));
        assert_eq!(list.name("lab/rig/alpha", (41, None)), by(41, None));
        let full = Some(GroupKey::literal("lab/other"));
        assert_eq!(list.name("lab/other", whole), full);
        assert_eq!(list.name("lab/other", (7, None)), full, "its own number");
        assert_eq!(held.said(), dictionary().digest());

        let renamed = |key| held.renamed(NamedKey::literal(key).expect("a key"), true);
        let entry = renamed("lab/rig/alpha").expect("an entry");
        assert_eq!(entry.text(), "lab/rig/alpha");
        assert_eq!(Some(GroupKey::from(entry.wire())), by(41, None));
        let below = renamed("lab/rig/gamma").expect("a key below an entry");
        assert_eq!(below.text(), "lab/rig/gamma");
        assert_eq!(Some(GroupKey::from(below.wire())), by(40, Some("/gamma")));
        assert_eq!(renamed("lab/other"), NamedKey::literal("lab/other"));

        let reads = GroupList::new(dictionary(), forms(false));
        assert_eq!(reads.said(), None);
        assert_eq!(reads.name("lab/rig/alpha", whole, true), None);
        assert!(reads.is(dictionary().digest().expect("a digest")));
    }

    /// How the same session names a key while a member has not shown that it holds the list: in full,
    /// by whatever its own tables name it. Turned red by an entry's number said still, or by a number of
    /// the session's own.
    #[cfg(feature = "group-key-form")]
    #[test]
    fn a_group_with_a_member_of_no_list_is_named_an_entry_in_full() {
        use crate::declare_form::GroupKey;
        use crate::named_key::{NamedKey, Prefix};
        use crate::wire_key::MappedId;
        let forms = GroupForms {
            names: true,
            vouched: true,
        };
        let list = GroupList::new(dictionary(), forms);
        let named = |key: &'static str, told| list.name(key, told, false);
        let full = |key| Some(GroupKey::literal(key));
        assert_eq!(named("lab/rig/alpha", (41, None)), full("lab/rig/alpha"));
        let below = named("lab/rig/gamma", (40, Some("/gamma")));
        assert_eq!(below, full("lab/rig/gamma"));
        assert_eq!(named("lab/rig/alpha", (0, None)), full("lab/rig/alpha"));
        assert_eq!(named("lab/other", (7, None)), full("lab/other"));

        let under = |key: &'static str, id, literal| {
            let id = MappedId::new(id).expect("an id");
            NamedKey::under(key, Prefix::of(id, literal)).expect("a key below the literal")
        };
        let entry = under("lab/rig/gamma", 40, "lab/rig");
        let renamed = list.renamed(entry, false).expect("an entry's number");
        assert_eq!(renamed.wire().id(), 0);
        assert_eq!(renamed.text(), "lab/rig/gamma");
        let own = list.renamed(under("lab/other", 7, "lab"), false);
        assert_eq!(own, NamedKey::literal("lab/other"));
    }

    /// A session names its groups' keys by a list only where it holds one, refused by a word that
    /// names the policy. Turned red by an open that goes on and names them whole.
    #[test]
    fn a_groups_list_form_with_no_list_is_refused_by_name() {
        let mut policy = SessionPolicy::defaults();
        assert_eq!(check_groups(&policy, false), Ok(()), "CONTROL: whole");
        let selected = policy.select_group_key_form(GroupKeyForm::Shared);
        assert_eq!(
            selected.is_ok(),
            cfg!(feature = "carries-group-key-form"),
            "a build that names no key so does not take the value"
        );
        if selected.is_ok() {
            assert_eq!(check_groups(&policy, true), Ok(()));
            let refused = check_groups(&policy, false).expect_err("no list");
            assert_eq!(refused, KeyIdsRefused::GroupsWithoutDictionary);
            assert!(refused.to_string().contains("group-key-form"));
        }
    }

    #[test]
    fn without_the_dictionary_the_same_ids_resolve_to_nothing() {
        let (peer, own) = (HashMap::new(), HashMap::<ExprId, String>::new());
        let spaces = MappingSpaces::with_own(&peer, &own);
        for body in [
            sender_mapped(41, None),
            receiver_mapped(41, None),
            sender_mapped(40, Some("/gamma")),
        ] {
            assert_eq!(
                resolve_wireexpr_in(&body, spaces),
                None,
                "an undeclared id is refused as upstream refuses it"
            );
        }
    }

    #[test]
    fn a_declared_id_is_read_before_the_dictionary_and_never_across_spaces() {
        let ids = dictionary();
        let mut peer = HashMap::new();
        peer.insert(41u64, "peer/declared".to_string());
        let mut own = HashMap::<ExprId, String>::new();
        own.insert(40, "ours/declared".to_string());
        let spaces = MappingSpaces::with_own(&peer, &own).with_shared(&ids);
        assert_eq!(
            resolve_wireexpr_in(&sender_mapped(41, None), spaces).as_deref(),
            Some("peer/declared"),
            "the peer's declaration of the id wins"
        );
        assert_eq!(
            resolve_wireexpr_in(&receiver_mapped(40, None), spaces).as_deref(),
            Some("ours/declared"),
            "our declaration of the id wins"
        );
        assert_eq!(
            resolve_wireexpr_in(&receiver_mapped(41, None), spaces).as_deref(),
            Some("lab/rig/alpha"),
            "M=0 does not read the peer's 41: our space lacks it, so the dictionary answers"
        );
    }

    #[test]
    fn an_id_the_dictionary_does_not_hold_still_resolves_to_nothing() {
        let ids = dictionary();
        let (peer, own) = (HashMap::new(), HashMap::<ExprId, String>::new());
        let spaces = MappingSpaces::with_own(&peer, &own).with_shared(&ids);
        assert_eq!(resolve_wireexpr_in(&sender_mapped(42, None), spaces), None);
        assert_eq!(
            resolve_wireexpr_in(&receiver_mapped(42, None), spaces),
            None
        );
    }

    #[test]
    fn the_bounded_form_answers_as_the_heap_form() {
        let ids = dictionary();
        let (peer, own) = (HashMap::new(), HashMap::<ExprId, String>::new());
        let spaces = MappingSpaces::with_own(&peer, &own).with_shared(&ids);
        let mut out = KeyexprBuf::new();
        let alone = sender_mapped(41, None);
        assert_eq!(
            resolve_wireexpr_into(&alone, spaces, (&mut out).into()),
            Ok(Some("lab/rig/alpha"))
        );
        let ours = receiver_mapped(40, Some("/gamma"));
        assert_eq!(
            resolve_wireexpr_into(&ours, spaces, (&mut out).into()),
            Ok(Some("lab/rig/gamma"))
        );
        let theirs = sender_mapped(40, Some("/gamma"));
        assert_eq!(
            resolve_wireexpr_into(&theirs, spaces, (&mut out).into()),
            Ok(Some("lab/rig/gamma"))
        );
        let unknown = receiver_mapped(42, None);
        assert_eq!(
            resolve_wireexpr_into(&unknown, spaces, (&mut out).into()),
            Ok(None)
        );
    }

    #[test]
    fn a_keyexpr_declared_on_a_dictionary_id_binds_the_dictionarys_key() {
        let ids = dictionary();
        let (peer, own) = (HashMap::new(), HashMap::<ExprId, String>::new());
        let spaces = MappingSpaces::with_own(&peer, &own).with_shared(&ids);
        assert_eq!(
            resolve_declared_keyexpr(&sender_mapped(40, Some("/delta")), spaces).as_deref(),
            Some("lab/rig/delta")
        );
        assert_eq!(
            resolve_declared_keyexpr(
                &sender_mapped(40, Some("/delta")),
                MappingSpaces::with_own(&peer, &own)
            ),
            None,
            "CONTROL: without the dictionary the scope names nothing"
        );
    }
}

/// One link's knowledge of the key ids: the form it names keys in, and the queries it keeps for
/// the replies that mirror them.
#[cfg(all(test, feature = "shared-key-ids"))]
mod link_keys_tests {
    use super::*;
    use crate::driver_loop::DictionaryRead;
    use alloc::format;
    use alloc::string::ToString;
    use alloc::vec;

    /// The queries a link of these tests remembers, more than any of them notes.
    const NOTED: usize = 8;

    fn dictionary() -> KeyIds {
        KeyIds::new([(40, "lab/rig"), (41, "lab/rig/alpha")]).expect("valid")
    }

    /// Whether an id the peer never declared is read in the dictionary, and whether a key is named
    /// by it, by what the peer announced, its role and the link's form: the same dictionary is read
    /// whatever the form and the role and named only as the form says to a peer that is no router, and so
    /// is none, and another is neither read nor named. A later Init stands in place of an earlier one, the link's log is told of another
    /// dictionary once, and the CONTROL is a link that holds none. Turned red by a reading or a
    /// naming that leaves out the announcement, by a reading that asks for the form, or by a naming that
    /// leaves out the form or the role.
    #[test]
    fn what_the_peer_announced_says_who_reads_and_names_by_the_dictionary() {
        let own = dictionary().digest();
        let other = KeyIds::new([(40, "lab/rig")]).expect("valid").digest();
        assert!(own.is_some() && other.is_some() && own != other);
        for form in [
            KeyWireForm::Shared,
            KeyWireForm::Declared,
            KeyWireForm::Literal,
        ] {
            let shared = form == KeyWireForm::Shared;
            let mut keys = LinkKeys::new(Some(dictionary()), form, NOTED);
            let mut judged = |digest: Option<u64>| {
                let told = keys.admit_peer_ids(digest);
                let asked = |router| (keys.reads_by_ids(), keys.names_by_ids(router).is_some());
                (told, asked(false), asked(true))
            };
            let unsaid = (false, (true, shared), (true, false));
            assert_eq!(judged(None), unsaid, "{form:?}: it announced none");
            let same = (false, (true, shared), (true, false));
            assert_eq!(judged(own), same, "{form:?}: the same");
            let apart = |told| (told, (false, false), (false, false));
            assert_eq!(judged(other), apart(shared), "{form:?}: another");
            assert_eq!(judged(other), apart(false), "{form:?}: told once");
            assert_eq!(judged(own), same, "{form:?}: the last Init's stands");
            let mut without = LinkKeys::new(None, form, NOTED);
            assert!(!without.admit_peer_ids(own), "{form:?}");
            assert!(!without.reads_by_ids(), "CONTROL {form:?}: none held");
            use crate::driver_loop::DictionaryRead;
            assert_eq!(without.dictionary_read(), DictionaryRead::Unread);
        }
    }

    /// A peer vouched for declares another key under an id of the dictionary: from there on no id is
    /// read in it, keys are named by it as before, each entry once the peer was told it, a link that
    /// keeps the node's declarations tells it each and that it went, and a later
    /// Init of no dictionary unsays none of it, but one of the same dictionary does. The dictionary's
    /// own key under its id, and any key under an id outside it, say nothing, and neither does any
    /// declaration of a peer that announced one. One read on no word of the deployment, on a link of another
    /// form, is apart by the same. Turned red by an
    /// id weighed without its key or by a declaration heard past the voucher
    /// (`LinkKeys::hear_key_declared`), or by an Init that forgets it (`LinkKeys::admit_peer_ids`).
    #[test]
    fn a_vouched_peer_is_apart_once_it_declares_another_key_under_an_id_of_the_dictionary() {
        let own = dictionary().digest();
        let other = KeyIds::new([(40, "lab/rig")]).expect("valid").digest();
        let mut keys = LinkKeys::new(Some(dictionary()), KeyWireForm::Shared, NOTED);
        assert!(keys.vouches());
        for (id, key) in [(41, "lab/rig/alpha"), (42, "lab/rig"), (7, "lab/own")] {
            assert!(!keys.hear_key_declared(id, key), "{id} {key}");
        }
        assert!(keys.vouches() && keys.reads_by_ids());
        let read = keys.dictionary_read();
        assert_eq!(read, crate::driver_loop::DictionaryRead::Vouched);
        assert!(keys.hear_key_declared(41, "lab/own"));
        assert!(!keys.hear_key_declared(40, "lab/own/too"), "told once");
        let _ = keys.admit_peer_ids(None);
        assert!(!keys.vouches() && !keys.reads_by_ids());
        // Those of its own space it reads on, as it names keys by them to the peer.
        let read = keys.dictionary_read();
        assert_eq!(read, crate::driver_loop::DictionaryRead::Ours);
        assert_eq!(keys.naming(), KeyNaming(KeyWireForm::Shared));
        let by_id = KeyWire::Shared {
            id: 41,
            suffix: None,
        };
        assert_eq!(keys.key_wire("lab/rig/alpha", false), by_id);
        assert!(keys.owes_entry(41, false));
        for router in [false, true] {
            assert!(!keys.withholds_declaration(41, "lab/rig/alpha", router));
            assert!(!keys.withholds_retraction(41, router));
        }
        let _ = keys.admit_peer_ids(own);
        assert!(keys.reads_by_ids(), "it announced the same after all");

        for (form, announced) in [
            (KeyWireForm::Shared, own),
            (KeyWireForm::Shared, other),
            (KeyWireForm::Declared, own),
        ] {
            let mut keys = LinkKeys::new(Some(dictionary()), form, NOTED);
            let _ = keys.admit_peer_ids(announced);
            let before = (keys.reads_by_ids(), keys.naming());
            assert!(!keys.hear_key_declared(41, "lab/own"), "{form:?}");
            assert_eq!((keys.reads_by_ids(), keys.naming()), before, "{form:?}");
        }
        for form in [KeyWireForm::Declared, KeyWireForm::Literal] {
            let mut keys = LinkKeys::new(Some(dictionary()), form, NOTED);
            assert!(!keys.vouches() && keys.reads_by_ids(), "{form:?}");
            assert!(keys.hear_key_declared(41, "lab/own"), "{form:?}");
            assert!(
                !keys.reads_by_ids() && keys.naming() == KeyNaming::of(form),
                "{form:?}"
            );
        }
    }

    /// What is read of a peer that announced no dictionary by a link of each form that may lose what it
    /// carries: its declarations by the dictionary, and every message once a number showed that it holds
    /// it, which a loss after that does not take back. A loss before it leaves nothing of the peer's read on
    /// a link nobody vouches by, where the declaration of a number of its own may be what was lost, and its
    /// declarations alone on one of `shared`. Turned red by a loss that moves nothing
    /// (`LinkKeys::miss`), or by a form that says how the peer is read (`LinkKeys::may_hold`).
    #[cfg(feature = "codec-frame")]
    #[test]
    fn a_link_that_loses_reads_a_silent_peer_whatever_its_form_until_it_lost_something() {
        use DictionaryRead::{Every, Ours, Said};
        for form in [
            KeyWireForm::Shared,
            KeyWireForm::Declared,
            KeyWireForm::Literal,
        ] {
            let shared = form == KeyWireForm::Shared;
            let of = || {
                let mut keys = LinkKeys::new(Some(dictionary()), form, NOTED);
                keys.note_loses(true);
                keys
            };
            let mut shown = of();
            assert_eq!(shown.dictionary_read(), Said, "{form:?}");
            assert!(shown.hear_number(41, true, false), "{form:?}");
            assert!(
                !shown.miss() && shown.dictionary_read() == Every,
                "{form:?}"
            );

            let mut lost = of();
            assert_eq!(lost.miss(), !shared, "{form:?}");
            assert!(!lost.miss(), "{form:?}: told once");
            let read = if shared { Said } else { Ours };
            assert_eq!(lost.dictionary_read(), read, "{form:?}");
            assert!(!lost.hear_number(41, true, false), "{form:?}");
            let _ = lost.admit_peer_ids(None);
            assert_eq!(lost.dictionary_read(), Said, "{form:?}: the next link");
        }
    }

    /// A stream reads every number of a peer that announced no dictionary until one of the peer's own
    /// numbers is missing: from there on none it was not heard to declare is read, nor shows anything, but
    /// where `shared` vouches for the peer or a number showed the dictionary before. The next link begins
    /// anew. Turned red by a loss counted over a link that loses alone, or against `shared`
    /// (`LinkKeys::miss`), or by a reading that asks nothing of it (`LinkKeys::reads_by_ids`).
    #[cfg(feature = "codec-frame")]
    #[test]
    fn a_stream_reads_a_silent_peer_until_a_number_of_its_is_missing() {
        use DictionaryRead::{Every, Ours, Vouched};
        for form in [
            KeyWireForm::Shared,
            KeyWireForm::Declared,
            KeyWireForm::Literal,
        ] {
            let shared = form == KeyWireForm::Shared;
            let of = || LinkKeys::new(Some(dictionary()), form, NOTED);
            let mut shown = of();
            assert_eq!(shown.dictionary_read(), Vouched, "{form:?}");
            assert!(shown.hear_number(41, true, false), "{form:?}");
            assert!(!shown.miss(), "{form:?}");
            assert_eq!(shown.dictionary_read(), Every, "{form:?}");

            let mut lost = of();
            assert_eq!(lost.miss(), !shared, "{form:?}");
            assert!(!lost.miss(), "{form:?}: told once");
            let read = if shared { Vouched } else { Ours };
            assert_eq!(lost.dictionary_read(), read, "{form:?}");
            assert_eq!(lost.reads_by_ids(), shared, "{form:?}");
            assert_eq!(lost.hear_number(41, true, false), shared, "{form:?}");
            let _ = lost.admit_peer_ids(None);
            assert_eq!(lost.dictionary_read(), Vouched, "{form:?}: the next link");
        }
    }

    /// The entry a message names its key by is owed to a peer that announced no dictionary until it is
    /// told on the link, whether or not it numbers keys of its own, and again on the next link; an id
    /// outside the dictionary, a literal, a router, a peer that announced a dictionary, another form
    /// and a link of none owe nothing. Turned red by a peer that said nothing taken to hold it
    /// (`LinkKeys::owes_entry`), or by entries told past their link (`LinkKeys::reopened`).
    #[cfg(feature = "declare-keyexpr")]
    #[test]
    fn a_peer_that_announced_no_dictionary_is_owed_each_entry_once() {
        let of = |form| LinkKeys::new(Some(dictionary()), form, NOTED);
        for numbers in [false, true] {
            let mut keys = of(KeyWireForm::Shared);
            if numbers {
                assert!(keys.hear_key_declared(41, "lab/own"));
            }
            assert!(keys.owes_entry(40, false) && keys.owes_entry(41, false));
            assert!(!keys.owes_entry(7, false), "no entry");
            assert!(!keys.owes_entry(41, true), "a router is declared each key");
            let wire = keys.key_wire("lab/rig/gamma", false);
            assert_eq!(keys.owed_first(wire, 0, false), Some(40));
            assert_eq!(keys.owed_first(KeyWire::Declared, 41, false), Some(41));
            assert_eq!(keys.owed_first(KeyWire::Literal, 41, false), None);
            keys.told_entry(41);
            keys.told_entry(7);
            assert!(!keys.owes_entry(41, false) && keys.owes_entry(40, false));
            #[cfg(feature = "session-reconnect")]
            {
                keys.reopened();
                assert!(keys.owes_entry(41, false), "the next link's peer");
            }
        }
        let mut other = of(KeyWireForm::Shared);
        let _ = other.admit_peer_ids(KeyIds::new([(40, "lab/rig")]).expect("valid").digest());
        for keys in [
            of(KeyWireForm::Shared).agreed(),
            other,
            of(KeyWireForm::Declared),
            of(KeyWireForm::Literal),
            LinkKeys::new(None, KeyWireForm::Declared, NOTED),
        ] {
            assert!(!keys.owes_entry(41, false), "{keys:?}");
        }
    }

    /// Under `shared`, over a link that may lose what it carries, every key goes whole to every peer
    /// but one that announced the dictionary, and to a router that announced it: none is told a
    /// declaration nor owed an entry, and a query by an id is replied to whole. The CONTROLs are that
    /// one peer, still named keys by its ids and told none beside them, and the links of the other
    /// forms, which name and declare each key as they do over a stream. The next link says itself
    /// whether it loses. Turned red by an id named to another peer there (`LinkKeys::goes_whole`), by a
    /// key declared there (`LinkKeys::keys_told`), or by the loss kept past the link
    /// (`LinkKeys::reopened`).
    #[test]
    fn a_shared_link_that_loses_names_a_key_by_an_id_only_to_a_peer_that_announced_it() {
        let of = |ids, form| {
            let mut keys = LinkKeys::new(ids, form, NOTED);
            keys.note_loses(true);
            keys.note_loses(false);
            keys
        };
        let held = |form| of(Some(dictionary()), form);
        let mut numbers = held(KeyWireForm::Shared);
        assert!(numbers.hear_key_declared(41, "lab/own"));
        let mut other = held(KeyWireForm::Shared);
        let _ = other.admit_peer_ids(KeyIds::new([(40, "lab/rig")]).expect("valid").digest());
        let peers = [
            (held(KeyWireForm::Shared), "silent"),
            (numbers, "numbers its own"),
            (other, "another"),
        ];
        let named = [("lab/rig/alpha", 41), ("lab/rig/gamma", 0), ("lab/own", 7)];
        let whole = |keys: &LinkKeys, router: bool, what: &str| {
            for (key, named) in named {
                let wire = keys.key_wire_under(key, named, router);
                assert_eq!(wire, KeyWire::Literal, "{key}, {what}");
            }
            assert_eq!(keys.keys_told(router), KeysTold::None, "{what}");
            assert!(!keys.owes_entry(41, router), "{what}");
            assert_ne!(keys.naming(), KeyNaming(KeyWireForm::Declared), "{what}");
        };
        for (mut keys, what) in peers {
            whole(&keys, false, what);
            whole(&keys, true, what);
            keys.note_request(1, 41, None, true, false);
            assert_eq!(keys.reply_key(1, "lab/rig/alpha"), ReplyKey::Literal);
            #[cfg(feature = "session-reconnect")]
            {
                keys.reopened();
                let next = keys.keys_told(true);
                assert_eq!(next, KeysTold::Every, "a next link that loses nothing");
            }
        }
        let same = held(KeyWireForm::Shared).agreed();
        whole(&same, true, "a router that announced it");
        assert_eq!(same.keys_told(false), KeysTold::None, "CONTROL");
        let by_ids = named.map(|(key, named)| same.key_wire_under(key, named, false));
        let below = KeyWire::Shared {
            id: 40,
            suffix: Some("/gamma"),
        };
        // The whole key 41 names goes as the session names it, which is the dictionary's own id.
        let expected = [KeyWire::Declared, below, KeyWire::Literal];
        assert_eq!(by_ids, expected, "CONTROL");
        let unmoved = [
            (Some(dictionary()), KeyWireForm::Declared, KeyWire::Declared),
            (None, KeyWireForm::Declared, KeyWire::Declared),
            (Some(dictionary()), KeyWireForm::Literal, KeyWire::Literal),
        ];
        for (ids, form, wire) in unmoved {
            for (keys, router) in [
                (of(ids.clone(), form), false),
                (of(ids, form).agreed(), true),
            ] {
                assert_eq!(keys.naming(), KeyNaming::of(form), "CONTROL");
                assert_eq!(keys.keys_told(router), KeysTold::Every, "CONTROL: {form:?}");
                let by = named.map(|(key, named)| keys.key_wire_under(key, named, router));
                assert_eq!(by, [wire; 3], "CONTROL: {form:?}");
            }
        }
    }

    /// How a link of `shared` names a key below an entry to its peer, by what the peer said and showed,
    /// over a stream and over a link that loses: (how the message names it, whether the entry is owed
    /// first, the keys told, what is read of the peer's numbers).
    fn cells(keys: &LinkKeys, router: bool) -> (&'static str, bool, KeysTold, DictionaryRead) {
        let named = match keys.key_wire("lab/rig/gamma", router) {
            KeyWire::Shared {
                id: 40,
                suffix: Some("/gamma"),
            } => "number",
            KeyWire::Declared => "declared",
            KeyWire::Literal => "whole",
            other => panic!("{other:?}"),
        };
        #[cfg(feature = "declare-keyexpr")]
        let owes = keys.owes_entry(40, router);
        #[cfg(not(feature = "declare-keyexpr"))]
        let owes = named == "number" && !keys.holds();
        (named, owes, keys.keys_told(router), keys.dictionary_read())
    }

    /// A link of `shared` whose peer announced `announced`, over a stream or a link that `loses`.
    fn link(announced: Option<u64>, loses: bool) -> LinkKeys {
        let mut keys = LinkKeys::new(Some(dictionary()), KeyWireForm::Shared, NOTED);
        keys.note_loses(loses);
        let _ = keys.admit_peer_ids(announced);
        keys
    }

    /// What a link sends its peer and reads of it by what the peer showed: one that said nothing is
    /// told an entry before the number of it over a stream and every key whole over a link that loses,
    /// as is one that numbers its own; one that named a key by a number it declared no key by, or is
    /// stated to hold the dictionary, is named the bare number over both, as one that announced the
    /// same is, told no key at all, and read in it whole. One that announced another, and a router
    /// whatever is stated of it, stay as they were. Turned red by a peer that showed the list still
    /// owed an entry (`LinkKeys::owes_entry`), named keys whole (`LinkKeys::names_by_ids`), read by its
    /// declarations alone (`LinkKeys::dictionary_read`), or told a key (`LinkKeys::keys_told`); in a
    /// build whose one form is `shared`, by a fallback read as that form (`KeyNaming`).
    #[test]
    fn a_link_names_keys_to_its_peer_by_what_the_peer_showed() {
        use DictionaryRead::{Every, Ours, Said, Vouched};
        let another = KeyIds::new([(40, "lab/else")]).expect("valid").digest();
        for loses in [false, true] {
            let unknown = link(None, loses);
            let mut shown = link(None, loses);
            assert!(shown.hear_number(41, true, false), "{loses}");
            let mut lacks = link(None, loses);
            assert!(lacks.hear_key_declared(41, "lab/own"));
            let by_number = ("number", false, KeysTold::None, Every);
            let outside = if loses {
                KeysTold::None
            } else {
                KeysTold::Outside
            };
            let (unknown_is, lacks_is, other_is) = if loses {
                let whole = |read| ("whole", false, KeysTold::None, read);
                (whole(Said), whole(Ours), whole(Ours))
            } else {
                let entry = |read| ("number", true, KeysTold::None, read);
                let other = ("declared", false, KeysTold::Every, Ours);
                (entry(Vouched), entry(Ours), other)
            };
            for (keys, is, what) in [
                (&unknown, unknown_is, "unknown"),
                (&shown, by_number, "shown by a number"),
                (&lacks, lacks_is, "numbers its own"),
                (
                    &link(dictionary().digest(), loses),
                    ("number", false, outside, Every),
                    "the same",
                ),
                (&link(another, loses), other_is, "another"),
            ] {
                assert_eq!(cells(keys, false), is, "{what}, loses: {loses}");
                let (named, owes, told, _) = cells(keys, true);
                let router = if loses {
                    ("whole", false, KeysTold::None)
                } else {
                    ("declared", false, KeysTold::Every)
                };
                assert_eq!((named, owes, told), router, "a router, {what}: {loses}");
            }
        }
    }

    /// A number shows that the peer holds the dictionary where it is one of it, the peer announced
    /// none and declared none of its own, and the link would have brought its declaration: over a link
    /// that loses, on the reliable channel, of a peer that has one, while nothing of it was missed.
    /// What it showed ends with the link; a declaration that shows otherwise outlasts it. Turned red by
    /// a number past a gap taken for one (`LinkKeys::miss`), or by one kept past its link
    /// (`PeerList::opens`).
    #[test]
    fn a_number_shows_the_dictionary_where_its_declaration_would_have_come() {
        for (loses, reliable, bands, shows) in [
            (false, true, false, true),
            (false, false, true, true),
            (true, true, false, true),
            (true, false, false, false),
            (true, true, true, false),
        ] {
            let mut keys = link(None, loses);
            assert!(!keys.hear_number(42, reliable, bands), "no entry of it");
            let what = format!("loses: {loses}, reliable: {reliable}, bands: {bands}");
            assert_eq!(keys.hear_number(41, reliable, bands), shows, "{what}");
            assert_eq!(keys.holds(), shows, "{what}");
        }
        #[cfg(feature = "codec-frame")]
        for loses in [false, true] {
            let mut keys = link(None, loses);
            keys.miss();
            assert_eq!(keys.hear_number(41, true, false), !loses, "past a gap");
        }
        let mut other = LinkKeys::new(Some(dictionary()), KeyWireForm::Declared, NOTED);
        let _ = other.admit_peer_ids(None);
        assert!(other.hear_number(41, true, false), "whatever the form");

        for loses in [false, true] {
            let mut keys = link(None, loses);
            assert!(keys.hear_number(41, true, false));
            let _ = keys.admit_peer_ids(None);
            assert!(keys.vouches(), "the next link's peer is to show it again");
            assert!(keys.hear_number(41, true, false));
            assert!(keys.hear_key_declared(41, "lab/own"), "it stands against");
            assert!(!keys.holds() && !keys.hear_number(41, true, false));
            let _ = keys.admit_peer_ids(None);
            assert!(!keys.vouches() && !keys.holds(), "and outlasts the link");
        }
    }

    /// A peer the deployment states to hold the dictionary is named keys by its numbers from the first
    /// message over either kind of link, and none where it is a router; what it announces or declares
    /// against the statement stands, for its life; and a link whose next node is not stated is as one
    /// nothing was stated of. The log of a link of `shared` was told as the other dictionary was
    /// announced, so only another form's is owed it here. Turned red by a statement that outweighs
    /// what the peer says (`PeerList::holds`), or one kept for the next node
    /// (`LinkKeys::state_holder`).
    #[cfg(feature = "group-key-form")]
    #[test]
    fn a_peer_stated_to_hold_the_dictionary_is_named_by_it_until_it_shows_otherwise() {
        let by_number = ("number", false, KeysTold::None, DictionaryRead::Every);
        let another = KeyIds::new([(40, "lab/else")]).expect("valid").digest();
        for loses in [false, true] {
            let nothing = cells(&link(None, loses), false);
            let mut keys = link(None, loses);
            assert!(!keys.state_holder(true));
            assert!(keys.is_stated_holder());
            assert_eq!(cells(&keys, false), by_number, "{loses}");
            assert_ne!(cells(&keys, true).0, "number", "a router, {loses}");
            keys.state_holder(false);
            assert_eq!(cells(&keys, false), nothing, "another node, {loses}");

            keys.state_holder(true);
            assert!(!keys.hear_key_declared(41, "lab/rig/alpha"), "its own key");
            assert!(keys.hear_key_declared(41, "lab/own"));
            assert!(!keys.holds(), "{loses}");
            let _ = keys.admit_peer_ids(None);
            keys.state_holder(true);
            assert!(!keys.holds(), "for its life, {loses}");

            let mut keys = link(another, loses);
            assert!(!keys.state_holder(true), "told as it was announced");
            assert_eq!(
                cells(&keys, false),
                cells(&link(another, loses), false),
                "{loses}"
            );
        }
        let mut keys = LinkKeys::new(Some(dictionary()), KeyWireForm::Declared, NOTED);
        let _ = keys.admit_peer_ids(another);
        assert!(keys.state_holder(true), "said by nothing else");
        let mut without = LinkKeys::new(None, KeyWireForm::Declared, NOTED);
        let _ = without.admit_peer_ids(None);
        assert!(!without.state_holder(true) && !without.is_stated_holder());
    }

    /// A query a peer that numbers keys of its own asks by its own id is not mirrored in the
    /// dictionary's entry of that number, which its reply is on, as the peer would read its own key;
    /// one it asks by an id of this node's space is. Turned red by a request noted whatever its space
    /// (`LinkKeys::note_request`).
    #[test]
    fn a_query_by_an_id_of_the_peers_own_is_not_mirrored_in_the_dictionary() {
        let mut keys = LinkKeys::new(Some(dictionary()), KeyWireForm::Shared, NOTED);
        keys.note_request(1, 41, None, true, false);
        assert_ne!(
            keys.reply_key(1, "lab/rig/alpha"),
            ReplyKey::Literal,
            "CONTROL: a peer read by the dictionary"
        );
        assert!(keys.hear_key_declared(41, "lab/rig/*"));
        keys.note_request(2, 41, None, true, false);
        assert_eq!(keys.reply_key(2, "lab/rig/alpha"), ReplyKey::Literal);
        keys.note_request(3, 41, None, false, false);
        assert_eq!(
            keys.reply_key(3, "lab/rig/alpha"),
            ReplyKey::Mirrored {
                id: 41,
                suffix: None,
                sender_mapping: true
            }
        );
    }

    /// Two dictionaries announce the same where they number the same keys by the same ids, whatever
    /// order they were given in, and one of an entry more, of a key under another id or of two ids
    /// changed about does not; one of no entry announces nothing. Turned red by a digest that leaves
    /// out the ids or takes the entries by their places.
    #[test]
    fn a_dictionarys_digest_is_its_entries() {
        let digest = |entries: &[(ExprId, &str)]| {
            KeyIds::new(entries.iter().copied())
                .expect("valid")
                .digest()
        };
        let own = digest(&[(3, "lab/a"), (5, "lab/b")]);
        assert_eq!(own, digest(&[(5, "lab/b"), (3, "lab/a")]));
        for other in [
            &[(3, "lab/a")][..],
            &[(3, "lab/a"), (6, "lab/b")],
            &[(5, "lab/a"), (3, "lab/b")],
        ] {
            assert_ne!(own, digest(other), "{other:?}");
        }
        assert_eq!(digest(&[]), None);
    }

    #[test]
    fn a_link_names_a_key_by_its_own_form() {
        let shared = LinkKeys::new(Some(dictionary()), KeyWireForm::Shared, NOTED).agreed();
        assert_eq!(
            shared.key_wire("lab/rig/alpha", false),
            KeyWire::Shared {
                id: 41,
                suffix: None
            }
        );
        assert_eq!(
            shared.key_wire("lab/rig/alpha", true),
            KeyWire::Declared,
            "a router is told the declared form"
        );
        let literal = LinkKeys::new(None, KeyWireForm::Literal, NOTED);
        assert_eq!(literal.key_wire("lab/rig/alpha", false), KeyWire::Literal);
        let declared = LinkKeys::new(Some(dictionary()), KeyWireForm::Declared, NOTED);
        assert_eq!(declared.key_wire("lab/rig/alpha", false), KeyWire::Declared);
    }

    /// Under `shared`, to a peer that is no router, the declaration of a key the dictionary holds
    /// is withheld under the dictionary's own id, and so is its retraction, which the id alone
    /// says; a key outside the dictionary, one it holds declared under another id, a router, and
    /// the declared and literal forms are declared and retracted. Turned red by a declaration
    /// withheld whose retraction is not, or the other way round, or by a router or another form
    /// withheld.
    #[test]
    fn only_a_dictionary_keys_declaration_on_a_shared_link_to_no_router_is_withheld() {
        let shared = LinkKeys::new(Some(dictionary()), KeyWireForm::Shared, NOTED).agreed();
        for (id, key) in [(40, "lab/rig"), (41, "lab/rig/alpha")] {
            assert!(shared.withholds_declaration(id, key, false), "{key}");
            assert!(shared.withholds_retraction(id, false), "{key}");
            assert!(
                !shared.withholds_declaration(id, key, true),
                "a router is declared every key"
            );
            assert!(!shared.withholds_retraction(id, true), "and told it went");
        }
        for (id, key, why) in [
            (42, "lab/mark", "a key outside the dictionary"),
            (43, "lab/rig/alpha/x", "a key it covers a prefix of"),
            (44, "lab/rig", "a second declaration of its key"),
        ] {
            assert!(!shared.withholds_declaration(id, key, false), "{why}");
            assert!(!shared.withholds_retraction(id, false), "{why}");
        }
        for form in [KeyWireForm::Declared, KeyWireForm::Literal] {
            let other = LinkKeys::new(Some(dictionary()), form, NOTED);
            assert!(!other.withholds_declaration(41, "lab/rig/alpha", false));
            assert!(!other.withholds_retraction(41, false));
        }
        let without = LinkKeys::new(None, KeyWireForm::Declared, NOTED);
        assert!(!without.withholds_declaration(41, "lab/rig/alpha", false));
        assert!(!without.withholds_retraction(41, false));
    }

    /// Under `shared` a peer that announced no dictionary is told no key at all, and still none once it
    /// declared a key of its own under an id of the dictionary; one that announced the same is told the keys outside it, and one that
    /// announced another, a router, the other forms and a link of no dictionary every one. Turned
    /// red by a silent peer told a number no message names (`LinkKeys::keys_told`). A link that keeps
    /// the node's declarations itself withholds the dictionary's from the peer that announced it
    /// alone, their retractions with them: turned red by one withheld from a peer that reads the id by
    /// its declaration (`LinkKeys::withholds_declaration`).
    #[test]
    fn a_silent_peer_of_a_shared_link_is_told_no_key() {
        let of = |form| LinkKeys::new(Some(dictionary()), form, NOTED);
        let silent = of(KeyWireForm::Shared);
        let mut numbers = of(KeyWireForm::Shared);
        assert!(numbers.hear_key_declared(41, "lab/own"));
        let mut other = of(KeyWireForm::Shared);
        let _ = other.admit_peer_ids(KeyIds::new([(40, "lab/rig")]).expect("valid").digest());
        for (keys, to_peer, what) in [
            (&silent, KeysTold::None, "silent"),
            (&numbers, KeysTold::None, "numbers its own"),
            (&of(KeyWireForm::Shared).agreed(), KeysTold::Outside, "same"),
            (&other, KeysTold::Every, "another"),
            (&of(KeyWireForm::Declared), KeysTold::Every, "declared"),
            (&of(KeyWireForm::Literal), KeysTold::Every, "literal"),
            (
                &LinkKeys::new(None, KeyWireForm::Declared, NOTED),
                KeysTold::Every,
                "no dictionary",
            ),
        ] {
            assert_eq!(keys.keys_told(true), KeysTold::Every, "a router, {what}");
            assert_eq!(keys.keys_told(false), to_peer, "{what}");
            for (id, key, inside) in [(41, "lab/rig/alpha", true), (42, "lab/mark", false)] {
                let held = to_peer == KeysTold::Outside && inside;
                assert_eq!(keys.withholds_declaration(id, key, false), held, "{what}");
                assert_eq!(keys.withholds_retraction(id, false), held, "{what}");
            }
        }
    }

    #[test]
    fn a_kept_query_is_mirrored_on_its_own_key_until_it_ends() {
        let mut keys = LinkKeys::new(Some(dictionary()), KeyWireForm::Shared, NOTED).agreed();
        keys.note_request(7, 40, Some("/gamma"), true, false);
        assert_eq!(
            keys.reply_key(7, "lab/rig/gamma"),
            ReplyKey::Mirrored {
                id: 40,
                suffix: Some("/gamma"),
                sender_mapping: false
            }
        );
        assert_eq!(
            keys.reply_key(7, "lab/rig/delta"),
            ReplyKey::Literal,
            "a reply on another key"
        );
        assert_eq!(
            keys.reply_key(7, "lab/rig"),
            ReplyKey::Literal,
            "a reply on the entry alone"
        );
        assert_eq!(
            keys.reply_key(7, "lab"),
            ReplyKey::Literal,
            "a reply on a key the entry is no prefix of"
        );
        assert_eq!(
            keys.reply_key(8, "lab/rig/gamma"),
            ReplyKey::Literal,
            "another query"
        );
        keys.forget_request(7);
        assert_eq!(
            keys.reply_key(7, "lab/rig/gamma"),
            ReplyKey::Literal,
            "an ended query is not kept"
        );
    }

    #[test]
    fn only_a_query_by_a_dictionary_id_on_a_shared_link_from_no_router_is_kept() {
        let mut keys = LinkKeys::new(Some(dictionary()), KeyWireForm::Shared, NOTED).agreed();
        keys.note_request(1, 0, Some("lab/rig/alpha"), true, false);
        keys.note_request(2, 99, None, true, false);
        keys.note_request(3, 41, None, true, true);
        for rid in [1, 2, 3] {
            assert_eq!(keys.reply_key(rid, "lab/rig/alpha"), ReplyKey::Literal);
        }
        let mut literal = LinkKeys::new(Some(dictionary()), KeyWireForm::Literal, NOTED);
        literal.note_request(4, 41, None, true, false);
        assert_eq!(literal.reply_key(4, "lab/rig/alpha"), ReplyKey::Literal);
        keys.note_request(5, 41, None, false, false);
        assert_eq!(
            keys.reply_key(5, "lab/rig/alpha"),
            ReplyKey::Mirrored {
                id: 41,
                suffix: None,
                sender_mapping: true
            },
            "CONTROL: a query by a dictionary id is kept, its bit turned"
        );
    }

    #[test]
    fn the_queries_kept_are_bounded_by_the_oldest_giving_way() {
        let mut keys = LinkKeys::new(Some(dictionary()), KeyWireForm::Shared, 3).agreed();
        for rid in 0..=3 {
            keys.note_request(rid, 41, None, true, false);
        }
        assert_eq!(keys.reply_key(0, "lab/rig/alpha"), ReplyKey::Literal);
        for rid in 1..=3 {
            assert_ne!(keys.reply_key(rid, "lab/rig/alpha"), ReplyKey::Literal);
        }
    }

    /// A query that ends leaves the others kept in the order they came, and one noted again is the
    /// newest and named by its last form. Turned red by a row let go of that takes a kept one with
    /// it, or by a query kept twice.
    #[test]
    fn an_ended_query_leaves_the_others_kept_oldest_first() {
        let mut keys = LinkKeys::new(Some(dictionary()), KeyWireForm::Shared, 3).agreed();
        let kept = |keys: &LinkKeys| {
            (1..=6)
                .filter(|rid| keys.reply_key(*rid, "lab/rig/alpha") != ReplyKey::Literal)
                .collect::<Vec<_>>()
        };
        for rid in 1..=3 {
            keys.note_request(rid, 41, None, true, false);
        }
        keys.forget_request(2);
        keys.forget_request(9);
        assert_eq!(kept(&keys), [1, 3]);
        keys.note_request(4, 41, None, true, false);
        assert_eq!(kept(&keys), [1, 3, 4], "in the place left");
        keys.note_request(1, 40, Some("/alpha"), true, false);
        assert_eq!(
            keys.reply_key(1, "lab/rig/alpha"),
            ReplyKey::Mirrored {
                id: 40,
                suffix: Some("/alpha"),
                sender_mapping: false
            },
            "noted again, in its last form"
        );
        keys.note_request(5, 41, None, true, false);
        assert_eq!(kept(&keys), [1, 4, 5], "3 was the oldest");
        keys.note_request(6, 41, None, true, false);
        assert_eq!(kept(&keys), [1, 5, 6]);
    }

    #[test]
    fn a_link_made_to_remember_no_query_remembers_one() {
        let mut keys = LinkKeys::new(Some(dictionary()), KeyWireForm::Shared, 0).agreed();
        keys.note_request(1, 41, None, true, false);
        assert_ne!(keys.reply_key(1, "lab/rig/alpha"), ReplyKey::Literal);
        keys.note_request(2, 41, None, true, false);
        assert_eq!(keys.reply_key(1, "lab/rig/alpha"), ReplyKey::Literal);
        assert_ne!(keys.reply_key(2, "lab/rig/alpha"), ReplyKey::Literal);
    }

    #[test]
    fn the_forms_stated_for_links_replace_one_another_and_a_name_reads_as_its_value() {
        let mut at_open = KeyIdsAtOpen {
            holders: Default::default(),
            ids: Some(dictionary()),
            links: vec![],
        };
        at_open
            .set_link("tcp/192.0.2.7:7447", KeyWireForm::Literal)
            .expect("the heap has room");
        at_open
            .set_link("tcp/192.0.2.7:7447", KeyWireForm::Shared)
            .expect("the heap has room");
        assert_eq!(
            at_open.links,
            [("tcp/192.0.2.7:7447".to_string(), KeyWireForm::Shared)]
        );
        let forms = at_open
            .forms(KeyWireForm::Declared, ROWS.into_iter())
            .expect("valid");
        assert!(forms.departs_from_declared());
        assert_eq!(forms.form_of(Some(AT_STATED)), KeyWireForm::Shared);
        assert!(!LinkKeyForms::session_only(KeyWireForm::Declared).departs_from_declared());
        assert_eq!(key_wire_form_named("literal"), Some(KeyWireForm::Literal));
        assert_eq!(key_wire_form_named("shared"), Some(KeyWireForm::Shared));
        assert_eq!(key_wire_form_named("declared"), Some(KeyWireForm::Declared));
        assert_eq!(key_wire_form_named("Shared"), None);
        assert!(form_in_domain(KeyWireForm::Declared));
    }
}

/// A reply that mirrors its query, as the bytes the link carries: the id and the rest, and the
/// header bits the decoder reads the space and the rest's presence from.
#[cfg(all(test, feature = "shared-key-ids", feature = "codec-response"))]
mod reply_frame_tests {
    use crate::network_message::{parse_frame_payload, NetworkMessage};
    use crate::response_build::{build_response_reply, set_response_keyexpr_aliased};
    use crate::wireexpr_resolve::id_and_suffix;
    use wz_codecs::wireexpr::WireexprOwnedVariant;
    use wz_codecs_test_support::TestWire;

    fn decoded(bytes: &[u8]) -> crate::wire::ResponseOwned {
        let mut parsed = parse_frame_payload(bytes).expect("the response parses");
        match parsed.pop() {
            Some(NetworkMessage::Response(response)) => *response,
            _ => panic!("one response"),
        }
    }

    #[test]
    fn a_mirrored_reply_carries_the_id_and_the_rest_in_the_receivers_space() {
        let mut response = build_response_reply(
            7,
            crate::wire_key::WireKey::literal("lab/rig/gamma").expect("a literal key"),
            b"answer",
        )
        .unwrap();
        set_response_keyexpr_aliased(&mut response, 40, Some("/gamma"), false).unwrap();
        let bytes = response.wire();
        assert_eq!(bytes[0] & 0x60, 0x20, "N set and M clear");
        let back = decoded(&bytes);
        assert!(matches!(
            back.keyexpr.body,
            WireexprOwnedVariant::WireexprNonlocal(_)
        ));
        assert_eq!(id_and_suffix(&back.keyexpr.body), (40, Some("/gamma")));
    }

    #[test]
    fn a_mirrored_reply_by_the_id_alone_in_the_senders_space_has_no_rest() {
        let mut response = build_response_reply(
            7,
            crate::wire_key::WireKey::literal("lab/rig/alpha").expect("a literal key"),
            b"answer",
        )
        .unwrap();
        set_response_keyexpr_aliased(&mut response, 41, None, true).unwrap();
        let bytes = response.wire();
        assert_eq!(bytes[0] & 0x60, 0x40, "N clear and M set");
        let back = decoded(&bytes);
        assert!(matches!(
            back.keyexpr.body,
            WireexprOwnedVariant::WireexprLocal(_)
        ));
        assert_eq!(id_and_suffix(&back.keyexpr.body), (41, None));
    }
}

/// A subscriber of a session that holds the dictionary hears a put sent by a dictionary id with
/// no declaration while its link says the peer holds it too; the same put on another link, or to
/// a session without the dictionary, is dropped.
#[cfg(all(test, feature = "shared-key-ids", feature = "pubsub-put"))]
mod registry_tests {
    use super::*;
    use crate::driver_loop::{DictionaryRead, IterationEvent, KeyTableReading};
    use crate::network_message::NetworkMessage;
    use crate::pubsub::SubscriberRegistry;
    use crate::push_build::build_push_aliased;
    use crate::sample::Reliability;
    use crate::sink::SampleRef;
    use alloc::boxed::Box;
    use alloc::string::ToString;
    use std::sync::{Arc, Mutex};

    fn dictionary() -> KeyIds {
        KeyIds::new([(40, "lab/rig"), (41, "lab/rig/alpha")]).expect("valid")
    }

    /// A registry with one subscriber on `lab/rig/**`, and the keys it hears.
    fn listening() -> (
        SubscriberRegistry<crate::sink::BoxedSink>,
        Arc<Mutex<alloc::vec::Vec<String>>>,
    ) {
        let mut registry = SubscriberRegistry::new();
        let heard = Arc::new(Mutex::new(alloc::vec::Vec::new()));
        let into = heard.clone();
        registry
            .register("lab/rig/**", move |sample: &SampleRef<'_>| {
                into.lock().unwrap().push(sample.keyexpr.to_string());
            })
            .expect("no quota is stated on this table");
        (registry, heard)
    }

    fn push_by_id(
        registry: &mut SubscriberRegistry<crate::sink::BoxedSink>,
        id: ExprId,
        suffix: Option<&str>,
    ) {
        let push = build_push_aliased(id, suffix, b"value").expect("a push");
        registry.dispatch(&NetworkMessage::Push(Box::new(push)), Reliability::Reliable);
    }

    #[test]
    fn a_put_by_a_dictionary_id_reaches_the_subscriber_with_no_declaration() {
        let (mut registry, heard) = listening();
        registry.set_shared_key_ids(dictionary());
        let tell = |registry: &mut SubscriberRegistry<crate::sink::BoxedSink>, read| {
            registry.follow_link(IterationEvent::KeyTable(
                KeyTableReading::UNAGREED.with_dictionary(match read {
                    true => DictionaryRead::Every,
                    false => DictionaryRead::Ours,
                }),
            ));
        };
        push_by_id(&mut registry, 41, None);
        assert!(heard.lock().unwrap().is_empty(), "a link that told nothing");
        tell(&mut registry, true);
        push_by_id(&mut registry, 41, None);
        push_by_id(&mut registry, 40, Some("/gamma"));
        tell(&mut registry, false);
        push_by_id(&mut registry, 41, None);
        assert_eq!(*heard.lock().unwrap(), ["lab/rig/alpha", "lab/rig/gamma"]);
    }

    #[test]
    fn a_session_without_the_dictionary_drops_the_undeclared_id() {
        let (mut registry, heard) = listening();
        push_by_id(&mut registry, 41, None);
        assert!(heard.lock().unwrap().is_empty());
    }
}

#[cfg(all(test, feature = "shared-key-ids"))]
mod document_tests {
    #[cfg(feature = "process-runtime")]
    use wz_host_test_support::{child_test, ran_alone};

    use super::*;
    use crate::json5::parse;
    use crate::limit_binding::LimitSpec;
    use crate::policy::SessionPolicy;
    use crate::policy_document::{resolve_document, statements_from_json5};
    use alloc::format;
    use alloc::string::ToString;
    use alloc::vec;

    /// The key-id refusals the reader of the `zext` member found in `tree`, in their order; a
    /// refusal of another kind fails the test.
    fn key_id_reasons(tree: &Json5Value) -> Vec<KeyIdsReason<'_>> {
        statements_from_json5(tree)
            .expect_err("the member is refused")
            .iter()
            .map(|refusal| match refusal.reason {
                Reason::KeyIds(reason) => reason,
                other => panic!("not a key-id refusal: {other:?}"),
            })
            .collect()
    }

    /// `member` as the `zext/key-ids` of a document.
    fn document(member: &str) -> Json5Value {
        parse(&format!(r#"{{ zext: {{ "key-ids": {member} }} }}"#)).expect("JSON5")
    }

    fn dictionary_of(entries: &[(ExprId, &str)]) -> Option<KeyIds> {
        Some(KeyIds::new(entries.iter().copied()).expect("a valid dictionary"))
    }

    fn links_of(links: &[(&str, KeyWireForm)]) -> Vec<(String, KeyWireForm)> {
        links
            .iter()
            .map(|(locator, form)| (locator.to_string(), *form))
            .collect()
    }

    #[test]
    fn the_member_is_read_into_the_dictionary_and_the_endpoints_forms() {
        let tree = document(
            r#"{
                dictionary: [ { id: 40, key: "lab/rig" }, { key: "lab/rig/alpha", id: 0x29 } ],
                links: [
                    { locator: "tcp/192.0.2.7:7447", form: "literal" },
                    { form: "declared", locator: "udp/192.0.2.8:7447" },
                ],
            }"#,
        );
        let read = statements_from_json5(&tree).expect("well formed");
        assert_eq!(
            read.key_ids,
            KeyIdsAtOpen {
                holders: Default::default(),
                ids: dictionary_of(&[(40, "lab/rig"), (41, "lab/rig/alpha")]),
                links: links_of(&[
                    ("tcp/192.0.2.7:7447", KeyWireForm::Literal),
                    ("udp/192.0.2.8:7447", KeyWireForm::Declared),
                ]),
            }
        );
        assert!(
            resolve_document(SessionPolicy::defaults(), &tree).is_ok(),
            "the policies resolve beside the member"
        );
    }

    /// The nodes stated to hold the dictionary, read by the tree and by the lexer alike: each by its zid
    /// as `z_id_to_string` writes it, the last byte first, with its leading zeros as zenoh-pico writes it
    /// or without as zenoh does. A zid read first byte first is none of them. A text that is no zid, a
    /// value that is no text, a list that is none and a member stated twice are refused by both.
    /// Turned red by another order of the bytes, or by a reader that takes what the other refuses.
    #[cfg(feature = "group-key-form")]
    #[test]
    fn the_nodes_stated_to_hold_the_dictionary_are_read_by_their_zids() {
        use crate::session_zid::SessionZid;
        let lexed = |member: &str| {
            read_member_in(
                &mut Lexer::new(member),
                8,
                DictionaryReading::of(member, None),
                form_in_domain,
            )
        };
        let short = SessionZid::from_array([0x01, 0x0a, 0x30]);
        let whole = SessionZid::from_array(core::array::from_fn::<u8, 16, _>(|at| at as u8 + 1));
        let written = crate::zid_hex::wide_hex(short.as_slice());
        let written = core::str::from_utf8(&written).expect("digits");
        assert_eq!(written, "00000000000000000000000000300a01", "CONTROL");
        for text in ["300a01", written] {
            let member =
                format!(r#"{{ holders: [ "{text}", "100f0e0d0c0b0a090807060504030201" ] }}"#);
            let tree = document(&member);
            let read = statements_from_json5(&tree).expect("well formed").key_ids;
            assert_eq!(lexed(&member), Ok(read.clone()), "{text}");
            assert!(
                read.holders.has(&short) && read.holders.has(&whole),
                "{text}"
            );
            let turned = SessionZid::from_array([0x30, 0x0a, 0x01]);
            assert!(!read.holders.has(&turned), "{text}");
            assert_eq!(
                read.forms(KeyWireForm::Declared, core::iter::empty())
                    .expect("no form is apart")
                    .holders(),
                &read.holders,
                "the session keeps them"
            );
        }
        assert_eq!(lexed("{ holders: [] }"), Ok(KeyIdsAtOpen::default()));

        let cases = [
            (
                "{ holders: {} }",
                vec![KeyIdsReason::NotAnArray { member: HOLDERS }],
            ),
            (
                r#"{ holders: [ "1", 2, "AB", "", "0000000000000000000000000000000001" ] }"#,
                (1..5).map(|at| KeyIdsReason::NotAZid { at }).collect(),
            ),
        ];
        for (member, reasons) in cases {
            assert_eq!(key_id_reasons(&document(member)), reasons, "{member}");
            assert_eq!(lexed(member), Err(Refused::Value), "{member}");
        }
        let twice = r#"{ holders: [ "1" ], holders: [ "2" ] }"#;
        assert!(statements_from_json5(&document(twice)).is_err());
        assert_eq!(lexed(twice), Err(Refused::Value));
    }

    /// What no open takes of the nodes stated, each told by its place: zid 0, a zid stated twice, in
    /// either way of writing it, and one node more than a group has members. The CONTROL is as many as
    /// it has. Turned red by an open that takes one (`ListHolders::check`).
    #[cfg(feature = "group-key-form")]
    #[test]
    fn an_open_refuses_a_holder_that_names_no_node_or_one_twice() {
        let policy = SessionPolicy::defaults();
        let of = |holders| KeyIdsAtOpen {
            holders,
            ..KeyIdsAtOpen::default()
        };
        let judged = |at_open: &KeyIdsAtOpen| {
            let judged = at_open.check_under(&policy);
            let forms = at_open.forms_under(&policy, core::iter::empty());
            assert_eq!(forms.map(|_| ()), judged, "both doors of the open");
            judged
        };
        for (texts, refused) in [
            (r#""1", "2""#, None),
            (
                r#""1", "0""#,
                Some(KeyIdsRefused::HolderOfZeroZid { at: 1 }),
            ),
            (
                r#""1", "2", "00000000000000000000000000000001""#,
                Some(KeyIdsRefused::HolderStatedTwice { at: 2 }),
            ),
        ] {
            let tree = document(&format!("{{ holders: [ {texts} ] }}"));
            let read = statements_from_json5(&tree).expect("well formed").key_ids;
            assert_eq!(judged(&read).err(), refused, "{texts}");
        }
        let limit = caps::MAX_GROUP_MEMBERS;
        let nodes = |count: usize| {
            of(ListHolders::new((1..=count as u128).collect()).expect("the heap has room"))
        };
        assert_eq!(judged(&nodes(limit)), Ok(()), "CONTROL");
        let stated = limit + 1;
        assert_eq!(
            judged(&nodes(stated)),
            Err(KeyIdsRefused::TooManyHolders { stated, limit })
        );
        let over =
            |stated: KeyIdsAtOpen, document| stated.over(document).expect("the heap has room");
        let kept = over(KeyIdsAtOpen::default(), nodes(2));
        assert_eq!(kept.holders, nodes(2).holders, "the document's stand");
        assert_eq!(over(nodes(1), kept).holders, nodes(1).holders);
    }

    /// A build without the capability reads no `holders` and refuses the document that states it.
    #[cfg(not(feature = "group-key-form"))]
    #[test]
    fn a_build_without_the_group_form_refuses_the_holders_by_name() {
        let member = r#"{ holders: [ "1" ] }"#;
        assert_eq!(
            key_id_reasons(&document(member)),
            vec![KeyIdsReason::UnknownMember { member: "holders" }]
        );
        let mut lex = Lexer::new(member);
        let read = DictionaryReading::of(member, None);
        assert_eq!(
            read_member_in(&mut lex, 8, read, form_in_domain),
            Err(Refused::Value)
        );
    }

    #[test]
    fn a_member_that_states_nothing_reads_as_no_key_ids() {
        for member in ["{}", "{ dictionary: [] }", "{ links: [] }"] {
            let read = statements_from_json5(&document(member))
                .expect("well formed")
                .key_ids;
            assert_eq!(read, KeyIdsAtOpen::default(), "{member}");
        }
        let tree = parse(r#"{ zext: { policies: {} } }"#).unwrap();
        assert_eq!(
            statements_from_json5(&tree).expect("well formed").key_ids,
            KeyIdsAtOpen::default(),
            "a document with no member states no key ids"
        );
    }

    /// Each rule of the dictionary and of the links, refused by its name.
    #[test]
    fn each_fault_of_the_member_is_refused_by_name() {
        let endpoint = "tcp/192.0.2.7:7447";
        let not_canonical = validate_keyexpr("lab//a").expect_err("not canonical");
        let cases: [(&str, Vec<KeyIdsReason<'static>>); 6] = [
            (
                r#"{ dictionary: [ { id: 0, key: "lab/a" } ] }"#,
                vec![KeyIdsReason::ZeroId { at: 0 }],
            ),
            (
                r#"{ dictionary: [ { id: 5, key: "lab/a" }, { id: 5, key: "lab/b" } ] }"#,
                vec![KeyIdsReason::DuplicateId { id: 5 }],
            ),
            (
                r#"{ dictionary: [ { id: 5, key: "lab/a" }, { id: 6, key: "lab/a" } ] }"#,
                vec![KeyIdsReason::DuplicateKey { key: "lab/a" }],
            ),
            (
                r#"{ dictionary: [ { id: 5, key: "lab//a" } ] }"#,
                vec![KeyIdsReason::NotAKeyExpr {
                    at: 0,
                    key: "lab//a",
                    refusal: not_canonical,
                }],
            ),
            (
                r#"{ links: [ { locator: "tcp/192.0.2.7:7447", form: "Literal" } ] }"#,
                vec![KeyIdsReason::UnknownForm {
                    locator: endpoint,
                    form: "Literal",
                }],
            ),
            (
                r#"{ links: [ { locator: "tcp/192.0.2.7:7447", form: "literal" },
                              { locator: "tcp/192.0.2.7:7447", form: "declared" } ] }"#,
                vec![KeyIdsReason::LinkStatedTwice { locator: endpoint }],
            ),
        ];
        for (member, expected) in cases {
            let tree = document(member);
            assert_eq!(key_id_reasons(&tree), expected, "{member}");
        }
    }

    /// The reasons `resolve_document` refuses `tree` for, in their order.
    fn resolution_reasons(tree: &Json5Value) -> Vec<Reason<'_>> {
        resolve_document(SessionPolicy::defaults(), tree)
            .expect_err("the document is refused")
            .iter()
            .map(|refusal| refusal.reason)
            .collect()
    }

    /// A `zext/key-ids` member whose dictionary names ids `1..=count`.
    fn dictionary_member(count: usize) -> String {
        let entries: Vec<String> = (1..=count)
            .map(|id| format!(r#"{{ id: {id}, key: "lab/k{id}" }}"#))
            .collect();
        format!("{{ dictionary: [ {} ] }}", entries.join(", "))
    }

    /// With no limit stated the dictionary is held to the build's `MAX_SHARED_KEY_IDS`, by the
    /// resolution, which knows the limit; the reader of the member alone does not count.
    #[test]
    fn a_dictionary_over_the_builds_limit_is_refused_by_name() {
        let limit = crate::caps::MAX_SHARED_KEY_IDS;
        if limit >= usize::from(ExprId::MAX) {
            // Every id a wireexpr has fits: no dictionary of distinct ids is over the limit.
            return;
        }
        let tree = document(&dictionary_member(limit + 1));
        assert!(statements_from_json5(&tree).is_ok());
        assert_eq!(
            resolution_reasons(&tree),
            [Reason::KeyIds(KeyIdsReason::TooMany {
                stated: limit + 1,
                limit
            })]
        );
        let at = document(&dictionary_member(limit));
        assert!(
            resolve_document(SessionPolicy::defaults(), &at).is_ok(),
            "CONTROL: as many entries as the limit"
        );
    }

    /// A document that states `MAX_SHARED_KEY_IDS` holds its own dictionary to that value: past
    /// it the document is refused by name, at it the dictionary is read.
    #[test]
    fn a_dictionary_over_the_limit_its_document_states_is_refused_by_name() {
        let stated = |limit: usize, count: usize| {
            parse(&format!(
                r#"{{ zext: {{ limits: {{ MAX_SHARED_KEY_IDS: {limit} }}, "key-ids": {} }} }}"#,
                dictionary_member(count)
            ))
            .expect("JSON5")
        };
        let over = stated(2, 3);
        if crate::limits::MaxSharedKeyIds::DOMAIN.is_singleton() {
            // A build that keeps the build's value alone refuses the statement itself.
            assert!(resolve_document(SessionPolicy::defaults(), &over).is_err());
            return;
        }
        assert_eq!(
            resolution_reasons(&over),
            [Reason::KeyIds(KeyIdsReason::TooMany {
                stated: 3,
                limit: 2
            })]
        );
        let at = resolve_document(SessionPolicy::defaults(), &stated(3, 3))
            .expect("as many entries as the limit the document states");
        assert_eq!(
            at.limits.session.max_shared_key_ids(),
            Quota::at_most(3),
            "the session the document opens holds the limit it states"
        );
    }

    #[test]
    fn a_form_the_domain_leaves_out_is_refused_and_the_others_kept() {
        let tree = parse(
            r#"{ links: [ { locator: "tcp/192.0.2.7:7447", form: "shared" },
                          { locator: "tcp/192.0.2.8:7447", form: "literal" } ] }"#,
        )
        .unwrap();
        let mut refusals = Refusals::new();
        let read = read_document_member(&tree, |form| form != KeyWireForm::Shared, &mut refusals);
        let reasons: Vec<Reason<'_>> = refusals.iter().map(|refusal| refusal.reason).collect();
        assert_eq!(
            reasons,
            [Reason::KeyIds(KeyIdsReason::FormOutsideDomain {
                locator: "tcp/192.0.2.7:7447",
                form: "shared",
            })]
        );
        assert_eq!(
            read.links,
            links_of(&[("tcp/192.0.2.8:7447", KeyWireForm::Literal)])
        );
    }

    /// The reader holds a form to the build's own domain of `key-wire-form`.
    #[test]
    fn the_build_domain_decides_each_form() {
        for form in [
            KeyWireForm::Declared,
            KeyWireForm::Shared,
            KeyWireForm::Literal,
        ] {
            let id = form.id();
            let tree = document(&format!(
                r#"{{ dictionary: [ {{ id: 40, key: "lab/rig" }} ],
                     links: [ {{ locator: "tcp/192.0.2.7:7447", form: "{id}" }} ] }}"#
            ));
            if form_in_domain(form) {
                assert!(statements_from_json5(&tree).is_ok(), "{id}");
            } else {
                assert_eq!(
                    key_id_reasons(&tree),
                    [KeyIdsReason::FormOutsideDomain {
                        locator: "tcp/192.0.2.7:7447",
                        form: id,
                    }],
                    "{id}"
                );
            }
        }
    }

    #[test]
    fn each_fault_of_shape_is_refused_by_name() {
        let cases: [(&str, Vec<KeyIdsReason<'static>>); 10] = [
            (
                r#"{ colour: "blue" }"#,
                vec![KeyIdsReason::UnknownMember { member: "colour" }],
            ),
            (
                "{ dictionary: {} }",
                vec![KeyIdsReason::NotAnArray { member: DICTIONARY }],
            ),
            (
                r#"{ links: "tcp/192.0.2.7:7447" }"#,
                vec![KeyIdsReason::NotAnArray { member: LINKS }],
            ),
            (
                "{ dictionary: [ 40 ] }",
                vec![KeyIdsReason::EntryNotAnObject {
                    member: DICTIONARY,
                    at: 0,
                }],
            ),
            (
                "{ dictionary: [ { id: 40 } ] }",
                vec![KeyIdsReason::MissingField {
                    member: DICTIONARY,
                    at: 0,
                    field: "key",
                }],
            ),
            (
                r#"{ dictionary: [ { id: 40, key: "lab/a", note: "x" } ] }"#,
                vec![KeyIdsReason::UnknownField {
                    member: DICTIONARY,
                    at: 0,
                    field: "note",
                }],
            ),
            (
                r#"{ dictionary: [ { id: 40, id: 41, key: "lab/a" } ] }"#,
                vec![KeyIdsReason::FieldStatedTwice {
                    member: DICTIONARY,
                    at: 0,
                    field: "id",
                }],
            ),
            (
                r#"{ dictionary: [ { id: 70000, key: "lab/a" }, { id: -1, key: "lab/b" },
                                   { id: "40", key: "lab/c" }, { id: 1.5, key: 7 } ] }"#,
                vec![
                    KeyIdsReason::NotAnId { at: 0 },
                    KeyIdsReason::NotAnId { at: 1 },
                    KeyIdsReason::NotAnId { at: 2 },
                    KeyIdsReason::NotAnId { at: 3 },
                    KeyIdsReason::NotAString {
                        member: DICTIONARY,
                        at: 3,
                        field: "key",
                    },
                ],
            ),
            (
                r#"{ links: [ { locator: "", form: "literal" } ] }"#,
                vec![KeyIdsReason::EmptyLocator { at: 0 }],
            ),
            (
                "{ links: [ { locator: 7, form: true } ] }",
                vec![
                    KeyIdsReason::NotAString {
                        member: LINKS,
                        at: 0,
                        field: "locator",
                    },
                    KeyIdsReason::NotAString {
                        member: LINKS,
                        at: 0,
                        field: "form",
                    },
                ],
            ),
        ];
        for (member, expected) in cases {
            let tree = document(member);
            assert_eq!(key_id_reasons(&tree), expected, "{member}");
        }
    }

    /// Every refusal the reader of the `zext` member found in `tree`, in their order.
    fn reasons_of(tree: &Json5Value) -> Vec<Reason<'_>> {
        statements_from_json5(tree)
            .expect_err("refused")
            .iter()
            .map(|refusal| refusal.reason)
            .collect()
    }

    #[test]
    fn a_member_stated_twice_or_of_the_wrong_kind_is_refused() {
        let twice = parse(r#"{ zext: { "key-ids": {}, "key-ids": {} } }"#).unwrap();
        assert_eq!(
            reasons_of(&twice),
            [Reason::MemberStatedTwice {
                member: "zext/key-ids"
            }]
        );
        let list_twice = document("{ dictionary: [], dictionary: [] }");
        assert_eq!(
            reasons_of(&list_twice),
            [Reason::MemberStatedTwice { member: DICTIONARY }]
        );
        let not_an_object = document("[]");
        assert_eq!(
            reasons_of(&not_an_object),
            [Reason::NotAnObject {
                member: "zext/key-ids"
            }]
        );
    }

    /// A refused member refuses the whole document, with every refusal of the policies beside
    /// it, in the one list the document's reader reports.
    #[test]
    fn a_refused_member_refuses_the_document_beside_the_policies() {
        let tree = parse(
            r#"{ zext: { policies: { "no-such-policy": "on" },
                       "key-ids": { dictionary: [ { id: 0, key: "lab/a" } ] } } }"#,
        )
        .unwrap();
        let refusals = resolve_document(SessionPolicy::defaults(), &tree).unwrap_err();
        let reasons: Vec<Reason<'_>> = refusals.iter().map(|refusal| refusal.reason).collect();
        assert_eq!(
            reasons,
            [
                Reason::KeyIds(KeyIdsReason::ZeroId { at: 0 }),
                Reason::UnknownPolicy {
                    policy: "no-such-policy",
                    value: "on"
                },
            ]
        );
        assert!(
            refusals
                .iter()
                .all(|refusal| refusal.layer == Origin::Document),
            "{refusals}"
        );
        assert_eq!(
            format!("{}", refusals.iter().next().expect("one")),
            "the document states id 0 in entry 0 of `zext/key-ids/dictionary`, and no key may \
             have it"
        );
    }

    /// The ids and keys named more than once are reported ascending, once each, whatever order
    /// the entries come in, and a dictionary given out of order reads by id and by key. Turned
    /// red by an ordering that compares other than the ids or the keys' bytes.
    #[test]
    fn repeats_are_reported_ascending_and_a_dictionary_reads_in_either_order() {
        let entries = [
            (0, 9, "lab/z"),
            (1, 3, "lab/b"),
            (2, 9, "lab/a"),
            (3, 3, "lab/z"),
            (4, 7, "lab/b"),
        ];
        let mut found = Vec::new();
        dictionary_faults(&entries, |fault| found.push(fault)).expect("the heap has room");
        assert_eq!(
            found,
            [
                Fault::DuplicateId { id: 3 },
                Fault::DuplicateId { id: 9 },
                Fault::DuplicateKey { key: "lab/b" },
                Fault::DuplicateKey { key: "lab/z" },
            ]
        );
        let ids = KeyIds::new([(30, "lab/c"), (10, "lab/b/x"), (20, "lab/a"), (40, "lab/b")])
            .expect("a dictionary");
        assert_eq!(
            ids.iter().collect::<Vec<_>>(),
            [(10, "lab/b/x"), (20, "lab/a"), (30, "lab/c"), (40, "lab/b")]
        );
        for (id, key) in [(10, "lab/b/x"), (20, "lab/a"), (30, "lab/c"), (40, "lab/b")] {
            assert_eq!(ids.id_of(key), Some(id), "{key}");
            assert_eq!(ids.key_of(id), Some(key), "{id}");
        }
        assert_eq!(ids.id_of("lab/b/"), None);
    }

    #[test]
    fn the_dictionary_rules_report_every_fault_and_the_door_the_first() {
        let entries = [
            (0, 0, "lab//a"),
            (1, 5, "lab/b"),
            (2, 5, "lab/b"),
            (3, 5, "lab/c"),
        ];
        let mut found = Vec::new();
        dictionary_faults(&entries, |fault| found.push(fault)).expect("the heap has room");
        assert_eq!(
            found,
            [
                Fault::ZeroId { at: 0 },
                Fault::NotAKeyExpr {
                    at: 0,
                    key: "lab//a",
                    refusal: validate_keyexpr("lab//a").expect_err("not canonical"),
                },
                Fault::DuplicateId { id: 5 },
                Fault::DuplicateKey { key: "lab/b" },
            ],
            "an id named three times is reported once"
        );
        assert_eq!(
            KeyIds::new(entries.iter().map(|&(_, id, key)| (id, key))),
            Err(KeyIdsRefused::ZeroId { at: 0 })
        );
    }

    #[test]
    fn the_callers_statements_go_over_the_documents() {
        let document = KeyIdsAtOpen {
            holders: Default::default(),
            ids: dictionary_of(&[(40, "lab/rig")]),
            links: links_of(&[
                ("tcp/192.0.2.7:7447", KeyWireForm::Literal),
                ("tcp/192.0.2.8:7447", KeyWireForm::Shared),
            ]),
        };
        assert_eq!(
            KeyIdsAtOpen::default()
                .over(document.clone())
                .expect("the heap has room"),
            document,
            "a caller that states nothing leaves the document's"
        );
        let door = KeyIdsAtOpen {
            holders: Default::default(),
            ids: dictionary_of(&[(7, "lab/other")]),
            links: links_of(&[("tcp/192.0.2.8:7447", KeyWireForm::Declared)]),
        };
        let composed = door.over(document.clone()).expect("the heap has room");
        assert_eq!(
            composed.ids, door.ids,
            "the caller's dictionary replaces it"
        );
        assert_eq!(
            composed.links,
            links_of(&[
                ("tcp/192.0.2.7:7447", KeyWireForm::Literal),
                ("tcp/192.0.2.8:7447", KeyWireForm::Declared),
            ]),
            "the caller's form of an endpoint replaces the document's for that endpoint alone"
        );
        let links_only = KeyIdsAtOpen {
            holders: Default::default(),
            ids: None,
            links: links_of(&[("tcp/192.0.2.9:7447", KeyWireForm::Literal)]),
        };
        let composed = links_only
            .over(document.clone())
            .expect("the heap has room");
        assert_eq!(
            composed.ids, document.ids,
            "no dictionary stated keeps the document's"
        );
        assert_eq!(composed.links.len(), 3);
    }

    /// The member `member` as the lexed reader reads it, whole: `None` when it is refused or when
    /// anything follows it.
    fn lexed(member: &str, max_depth: usize) -> Option<KeyIdsAtOpen> {
        let mut lex = Lexer::new(member);
        let reading = DictionaryReading::of(member, None);
        let read = read_member_in(&mut lex, max_depth, reading, form_in_domain).ok()?;
        lex.skip_trivia().ok()?;
        lex.at_end().then_some(read)
    }

    /// The reader that walks the member with no tree reads every member as the tree reader does:
    /// the same key ids for one it accepts, a refusal for one it refuses, the escapes of a string
    /// resolved alike.
    #[test]
    fn the_lexed_reader_reads_each_member_as_the_tree_reader_does() {
        let members = [
            r#"{
                dictionary: [ { id: 40, key: "lab/rig" }, { key: "lab/rig/alpha", id: 0x29 } ],
                links: [
                    { locator: "tcp/192.0.2.7:7447", form: "literal" },
                    { form: "declared", locator: "udp/192.0.2.8:7447" },
                ],
            }"#,
            "{}",
            "{ dictionary: [] }",
            "{ links: [] }",
            r#"{ dictionary: [ { id: 7, key: 'lab\/rig' } ] }"#,
            r#"{ "dictionary": [ { "id": 7, "key": "lab/rig" } ], }"#,
            r#"{ dictionary: [ { id: 0, key: "lab/a" } ] }"#,
            r#"{ dictionary: [ { id: 5, key: "lab/a" }, { id: 5, key: "lab/b" } ] }"#,
            r#"{ dictionary: [ { id: 5, key: "lab/a" }, { id: 6, key: "lab/a" } ] }"#,
            r#"{ dictionary: [ { id: 5, key: "lab//a" } ] }"#,
            r#"{ links: [ { locator: "tcp/192.0.2.7:7447", form: "Literal" } ] }"#,
            r#"{ links: [ { locator: "tcp/192.0.2.7:7447", form: "literal" },
                          { locator: "tcp/192.0.2.7:7447", form: "declared" } ] }"#,
            r#"{ links: [ { locator: "", form: "literal" } ] }"#,
            r#"{ colour: "blue" }"#,
            "{ dictionary: {} }",
            r#"{ links: "tcp/192.0.2.7:7447" }"#,
            "{ dictionary: [ 40 ] }",
            "{ dictionary: [ { id: 40 } ] }",
            r#"{ dictionary: [ { id: 40, key: "lab/a", note: "x" } ] }"#,
            r#"{ dictionary: [ { id: 40, id: 41, key: "lab/a" } ] }"#,
            r#"{ dictionary: [ { id: 70000, key: "lab/a" } ] }"#,
            r#"{ dictionary: [ { id: -1, key: "lab/b" } ] }"#,
            r#"{ dictionary: [ { id: "40", key: "lab/c" } ] }"#,
            r#"{ dictionary: [ { id: 1.5, key: "lab/d" } ] }"#,
            r#"{ dictionary: [ { id: 40, key: 7 } ] }"#,
            "{ dictionary: [], dictionary: [] }",
            "[]",
            r#""lab/rig""#,
        ];
        for member in members {
            let tree = statements_from_json5(&document(member))
                .ok()
                .map(|read| read.key_ids);
            assert_eq!(lexed(member, 16), tree, "{member}");
        }
        assert!(
            lexed(r#"{ dictionary: [ { id: 40, key: "lab/rig" } ] }"#, 16).is_some(),
            "CONTROL: a member the two readers accept is read"
        );
    }

    /// The dictionary the list `list` states beside the live one, and what is left unread.
    fn beside<'t>(
        list: &'t str,
        live: Option<&KeyIds>,
    ) -> Result<(Option<KeyIds>, &'t str), Refused> {
        let mut lex = Lexer::new(list);
        let reading = DictionaryReading::of(list, None).beside(live);
        let read = lexed_dictionary(&mut lex, 2, reading)?;
        Ok((read, lex.ahead()))
    }

    /// What a dictionary is named with that keeps no document.
    #[cfg(feature = "process-runtime")]
    const NOTHING: Option<(&u8, core::iter::Empty<usize>)> = None;

    /// The bytes of the place [`PLACED`] answers.
    #[cfg(feature = "process-runtime")]
    const PLACE: usize = 2048;

    #[cfg(feature = "process-runtime")]
    unsafe fn place(ask: DoorAsk) -> Option<(core::ptr::NonNull<u8>, usize)> {
        /// The bytes of a place, on a block's alignment.
        #[repr(C, align(16))]
        struct Place([u8; PLACE]);
        const _: () = assert!(core::mem::align_of::<Place>() >= BLOCK_ALIGN);
        match ask {
            DoorAsk::Take(bytes) => (bytes <= PLACE).then(|| {
                let place = std::boxed::Box::new(Place([0; PLACE]));
                (
                    core::ptr::NonNull::from(std::boxed::Box::leak(place)).cast(),
                    PLACE,
                )
            }),
            DoorAsk::Give(at, PLACE) => {
                // SAFETY: the caller's: a block of the place's bytes is one leaked above.
                drop(unsafe { std::boxed::Box::from_raw(at.cast::<Place>().as_ptr()) });
                None
            }
            DoorAsk::Give(at, bytes) => Some((at, bytes)),
        }
    }

    /// A door that answers places of a size of their own, as a program's pool does.
    // SAFETY: `place` answers a block of its own, which it takes back.
    #[cfg(feature = "process-runtime")]
    const PLACED: Option<BlockDoor> = Some(unsafe { BlockDoor::new(place) });

    /// The dictionary the member `dictionary` of the document `document` states, in a place.
    #[cfg(feature = "process-runtime")]
    fn placed_of(document: &str) -> KeyIds {
        let mut lex = Lexer::new(document);
        let reading = DictionaryReading::of(document, PLACED);
        let read = read_member_in(&mut lex, 16, reading, form_in_domain).expect("a member");
        read.ids.expect("entries")
    }

    const LIST: &str = r#"[ { id: 4, key: "lab/a/one" }, { key: "lab/b/two", id: 9 },
        /* { */ { id: 7, key: "lab/c/three" } ]"#;

    /// A list written as the live dictionary's is that dictionary, stepped over whole, and one that
    /// names the same entries another way is it too. The CONTROL is the same list with none live, a
    /// dictionary of its own. Turned red by a list read into a second dictionary.
    #[test]
    fn a_list_the_live_dictionary_states_is_that_dictionary() {
        let live = beside(LIST, None).expect("read").0.expect("entries");
        assert_eq!(live.list(), Some(LIST), "the dictionary keeps its list");
        let again = format!("{LIST}, links: []");
        let (read, rest) = beside(&again, Some(&live)).expect("read");
        assert!(read.expect("entries").is(&live));
        assert_eq!(rest, ", links: []");
        let otherwise = r#"[{"id":9,"key":"lab/b/two"},{"id":7,"key":"lab\/c/three"},{"id":4,"key":"lab/a/one"}]"#;
        let (read, _) = beside(otherwise, Some(&live)).expect("read");
        assert!(read.expect("entries").is(&live));
        let apart = beside(LIST, None).expect("read").0.expect("entries");
        assert!(!apart.is(&live), "CONTROL: none is live");
        assert_eq!(apart, live);
    }

    /// A list that departs from the live dictionary's at any byte is read as with none live: the
    /// same entries, or refused alike, and as much of it read. Turned red by an entry taken of the
    /// live dictionary past the first difference, or reading that goes on anywhere but after it.
    #[test]
    fn a_list_that_departs_from_the_live_one_is_read_from_there() {
        let live = beside(LIST, None).expect("read").0.expect("entries");
        for at in 0..LIST.len() {
            let (head, tail) = LIST.split_at(at);
            let after = tail.get(1..).expect("one byte a character");
            for other in ["", "0", "x", "\"", ",", "]", " ", "/"] {
                let list = format!("{head}{other}{after} rest");
                let alone = beside(&list, None);
                assert_eq!(beside(&list, Some(&live)), alone, "{list}");
            }
        }
        let more = LIST.replace(" ]", r#", { id: 1, key: "lab/d" } ]"#);
        let (read, rest) = beside(&more, Some(&live)).expect("read");
        assert_eq!(
            read.expect("entries").iter().collect::<Vec<_>>(),
            [
                (1, "lab/d"),
                (4, "lab/a/one"),
                (7, "lab/c/three"),
                (9, "lab/b/two"),
            ]
        );
        assert_eq!(rest, "");
    }

    /// A list that would take more memory beside its keys than keys held apart do is kept as its
    /// keys alone, and so is one with a key written with an escape; each reads both ways. Turned
    /// red by a wide list kept, or a key read where the document's was.
    #[test]
    fn a_wide_list_and_one_with_an_escape_are_kept_as_their_keys() {
        let wide = format!(
            r#"[ {}{{ id: 4, key: "lab/a" }}, {{ id: 2, key: "lab/b" }} ]"#,
            " ".repeat(200)
        );
        let escaped = r#"[{id:4,key:"lab/a"},{id:2,key:"lab\/b"}]"#;
        for list in [&wide, escaped] {
            let ids = beside(list, None).expect("read").0.expect("entries");
            assert_eq!(ids.list(), None, "{list}");
            assert_eq!(ids.0.text().len(), "lab/alab/b".len(), "{list}");
            assert_eq!(ids.iter().collect::<Vec<_>>(), [(2, "lab/b"), (4, "lab/a")]);
            assert_eq!((ids.id_of("lab/a"), ids.id_of("lab/b")), (Some(4), Some(2)));
            let (read, _) = beside(list, Some(&ids)).expect("read");
            assert!(read.expect("entries").is(&ids), "{list}");
        }
    }

    /// The list of a live dictionary is stepped over only where the reader may go as deep as it
    /// nests. Turned red by a list known before its depth is asked.
    #[test]
    fn a_live_list_deeper_than_the_bound_is_refused() {
        let live = beside(LIST, None).expect("read").0.expect("entries");
        assert_eq!(
            lexed_dictionary(
                &mut Lexer::new(LIST),
                1,
                DictionaryReading::of(LIST, None).beside(Some(&live))
            ),
            Err(Refused::Value)
        );
    }

    /// A dictionary the process named is the one the next reading finds, while one holds it. Turned
    /// red by a dictionary named and not found.
    #[cfg(feature = "process-runtime")]
    #[test]
    fn a_dictionary_named_is_the_live_one() {
        if ran_alone(child_test(
            "shared_key_ids::document_tests::a_dictionary_named_is_the_live_one",
        )) {
            return;
        }
        let member = format!("{{ dictionary: {LIST} }}");
        let first = placed_of(&member).named(NOTHING);
        assert!(KeyIds::live().is_some_and(|live| live.is(&first)));
    }

    /// A dictionary named with its document is known by the document's bytes, with what its reader
    /// put beside it, and names its keys as before; a document that states the same list is not that
    /// document, and shares the dictionary by its list. Turned red by a key read where the list
    /// alone had it, or a document known by its list.
    #[cfg(feature = "process-runtime")]
    #[test]
    fn a_dictionary_named_with_its_document_is_known_by_the_document() {
        let whole = format!("{{links:[],dictionary:{LIST}}}");
        let other = format!("{{dictionary:{LIST}}}");
        let ids = placed_of(&whole);
        assert!(!ids.is_of(whole.as_bytes()), "not named");
        let kept = ids.named(Some((&(7u8, 40_000u32), [9, 0, usize::MAX].into_iter())));
        assert!(kept.is_of(whole.as_bytes()) && !kept.is_of(other.as_bytes()));
        let (value, numbers) = kept.beside::<(u8, u32)>().expect("kept");
        assert_eq!(value, (7, 40_000));
        assert!(numbers.eq([9, 0, usize::MAX]));
        assert!(kept.beside::<(u32, u8)>().is_none(), "of another type");
        assert_eq!(kept.list(), Some(LIST));
        assert_eq!(kept.key_of(9), Some("lab/b/two"));
        assert_eq!(kept.id_of("lab/c/three"), Some(7));
        let (read, rest) = beside(LIST, Some(&kept)).expect("read");
        assert!(read.expect("entries").is(&kept));
        assert_eq!(rest, "");
        let more = LIST.replace(" ]", r#", { id: 1, key: "lab/d" } ]"#);
        let read = beside(&more, Some(&kept)).expect("read").0;
        assert_eq!(read.expect("entries").key_of(9), Some("lab/b/two"));
    }

    /// A dictionary keeps its document only as it is first named, by its one holder, where the
    /// document lies whole in its place with room past it for what is put beside it. Turned red by a
    /// block written under a holder or after it is named, a document kept of a block that holds the
    /// list alone, or a value put past the block.
    #[cfg(feature = "process-runtime")]
    #[test]
    fn a_dictionary_is_kept_with_its_document_as_it_is_first_named() {
        let whole = format!("{{ dictionary: {LIST} }}");
        let keeps = |ids: KeyIds, document: &str| {
            let named = ids.named(Some((&1u8, core::iter::empty())));
            assert_eq!(
                named.beside::<u8>().is_some(),
                named.is_of(document.as_bytes())
            );
            named.is_of(document.as_bytes())
        };
        assert!(keeps(placed_of(&whole), &whole), "CONTROL: one holder");
        let held = placed_of(&whole);
        assert!(!keeps(held.clone(), &whole), "another holder reads it");
        assert!(!keeps(held.named(NOTHING), &whole), "named before");
        let ids = lexed(&whole, 16).and_then(|read| read.ids);
        assert!(!keeps(ids.expect("entries"), &whole), "no place of its own");
        let wide = format!("{{{} dictionary: {LIST} }}", " ".repeat(PLACE));
        let ids = placed_of(&wide);
        assert_eq!(ids.list(), Some(LIST), "the list alone");
        assert!(!keeps(ids, &wide), "wider than the place");
        let filled = placed_of(&whole).named(Some((&1u8, 0..PLACE)));
        assert!(!filled.is_of(whole.as_bytes()), "refused, nothing is kept");
        assert!(filled.beside::<u8>().is_none());
        assert_eq!(filled.key_of(9), Some("lab/b/two"));
    }

    /// The last holder of a dictionary read of a document gives back all it takes: its block, which
    /// is no more than an eighth wider than what it holds. Turned red by a reference of the
    /// process's left holding it, or a block kept as wide as it was guessed.
    #[cfg(all(feature = "process-runtime", not(feature = "heap-tables-refused")))]
    #[test]
    fn the_last_holder_of_a_dictionary_gives_back_its_block() {
        if ran_alone(child_test(
            "shared_key_ids::document_tests::the_last_holder_of_a_dictionary_gives_back_its_block",
        )) {
            return;
        }
        let whole = block::held_bytes(3, LIST.len());
        let member = format!("{{ dictionary: {LIST} }}");
        let read = lexed(&member, 16).and_then(|read| read.ids);
        let ((), weight) = crate::test_heap::weighed(|| drop(read));
        assert_eq!(weight.blocks, 0, "{weight:?}");
        assert!(
            (whole..=whole + whole / 8).contains(&weight.given_back),
            "{weight:?}"
        );
    }

    /// A dictionary read of a document takes one block. One that is live takes none. Turned red by
    /// rows that grow as they are read, or a key given a block of its own.
    #[cfg(not(feature = "heap-tables-refused"))]
    #[test]
    fn a_dictionary_takes_one_block_and_one_that_is_live_none() {
        let entries: Vec<String> = (100..124)
            .map(|id| format!(r#"{{"id":{id},"key":"lab/rig/{id}"}}"#))
            .collect();
        let list = format!("[{}]", entries.join(","));
        let document = format!("{list},links:[]}}}}}}");
        let (read, weight) = crate::test_heap::weighed(|| beside(&document, None));
        let live = read.expect("read").0.expect("entries");
        assert_eq!(live.len(), 24);
        assert_eq!(weight.blocks, 1, "{weight:?}");
        assert_eq!(weight.given_back, 0, "{weight:?}");
        let held = block::held_bytes(24, list.len());
        assert!(
            (held..=held + held / 8).contains(&weight.taken),
            "{weight:?}"
        );
        let (again, weight) = crate::test_heap::weighed(|| beside(&document, Some(&live)));
        assert!(again.expect("read").0.expect("entries").is(&live));
        assert_eq!(weight, crate::test_heap::Weight::default());
    }

    /// The member nests no deeper than the reader is let go: an entry is its third level, so a
    /// reader let go two levels refuses a list with an entry and reads an empty one.
    #[test]
    fn the_lexed_reader_refuses_a_member_deeper_than_its_bound() {
        let entry = r#"{ dictionary: [ { id: 40, key: "lab/rig" } ] }"#;
        assert!(lexed(entry, 2).is_none(), "an entry past the bound is read");
        assert!(
            lexed(entry, 3).is_some(),
            "CONTROL: the entry within the bound"
        );
        assert_eq!(
            lexed("{ dictionary: [] }", 2),
            Some(KeyIdsAtOpen::default()),
            "an empty list is within two levels"
        );
        assert!(lexed("{}", 0).is_none(), "no level at all reads no object");
    }
}

/// The key-wire forms with no dictionary: what a link and an open of a build with the forms hold,
/// with `shared-key-ids` or without it.
#[cfg(test)]
mod forms_tests {
    use super::*;

    /// A link that holds no dictionary names a key as its form says: the declared form as the
    /// session names it, the literal whole. `shared` was refused at the open of such a link, so a
    /// link handed it anyway names as upstream does. Turned red by a link that names a key whole
    /// under `declared` or by its declaration under `literal`.
    #[test]
    fn a_link_with_no_dictionary_names_a_key_by_its_form() {
        let declared = LinkKeys::of_form(KeyWireForm::Declared);
        assert_eq!(declared.naming(), KeyNaming(KeyWireForm::Declared));
        assert_eq!(declared.key_wire("lab/rig", false), KeyWire::Declared);
        let literal = LinkKeys::of_form(KeyWireForm::Literal);
        assert_eq!(literal.key_wire("lab/rig", false), KeyWire::Literal);
        assert_eq!(
            literal.key_wire("lab/rig", true),
            KeyWire::Literal,
            "the literal reads the same at a router"
        );
        assert_eq!(
            LinkKeys::of_form(KeyWireForm::Shared).key_wire("lab/rig", false),
            KeyWire::Declared
        );
    }

    /// An open handed no dictionary takes every form but `shared`, for the session and for an
    /// endpoint, and refuses `shared` by name for either. Turned red by forms that let `shared`
    /// through with nothing to name a key by, or that refuse `literal` for want of a dictionary.
    #[test]
    fn an_open_with_no_dictionary_refuses_shared_alone() {
        const AT: &str = "tcp/192.0.2.7:7447";
        let mut at_open = KeyIdsAtOpen::default();
        assert!(!at_open.holds_dictionary());
        at_open
            .set_link(AT, KeyWireForm::Literal)
            .expect("the heap has room");
        let forms = at_open
            .forms(KeyWireForm::Declared, ROWS.into_iter())
            .expect("no form but shared needs a dictionary");
        assert_eq!(forms.form_of(Some(AT_STATED)), KeyWireForm::Literal);
        assert_eq!(forms.form_of(Some(AT_UNSTATED)), KeyWireForm::Declared);
        assert!(forms.departs_from_declared());
        assert_eq!(
            at_open.forms(KeyWireForm::Shared, ROWS.into_iter()),
            Err(KeyIdsRefused::SharedWithoutDictionary),
            "the session's form"
        );
        at_open
            .set_link(AT, KeyWireForm::Shared)
            .expect("the heap has room");
        assert_eq!(
            at_open.forms(KeyWireForm::Declared, ROWS.into_iter()),
            Err(KeyIdsRefused::SharedWithoutDictionary),
            "an endpoint's form"
        );
        assert_eq!(
            check_open(KeyWireForm::Declared, false),
            Ok(()),
            "CONTROL: the declared form opens with no dictionary"
        );
    }

    /// A link under `on-use` declares at a first use and names a key outside one whole, and one
    /// of the `declared` form does neither. What its peer was told is the link's record of its
    /// declarations (`declared_keyexprs::LinkKeyexprs::was_told`). Turned red by `on-use` read as
    /// the `declared` form, or by a key outside a first use named by a declaration.
    #[cfg(feature = "keyexpr-declare-on-use")]
    #[test]
    fn an_on_use_link_declares_at_a_first_use_and_names_other_keys_whole() {
        let on_use = LinkKeys::of_form(KeyWireForm::OnUse);
        assert!(on_use.declares_on_use());
        assert_eq!(on_use.key_wire("lab/rig", false), KeyWire::Literal);
        assert_eq!(on_use.key_wire("lab/rig", true), KeyWire::Literal);
        let declared = LinkKeys::of_form(KeyWireForm::Declared);
        assert!(!declared.declares_on_use(), "CONTROL: upstream's form");
    }

    /// A link of the `declared` form under `south-on-interest` is told its declarations at their
    /// first use and names a key outside one whole; to a node south of this one a declaration may
    /// go only where an Interest its peer holds asks for every key or for one that meets it, at
    /// most as many Interests kept as the link's bound, an Interest asked again under its id in
    /// place of the one kept, and one ended asking for nothing. A link of another form keeps no
    /// Interest. Turned red by an Interest kept past its end or its bound, a key told south
    /// unasked, or a link to a node north of this one gated on what it asked.
    #[cfg(feature = "keyexpr-declare-on-interest")]
    #[test]
    fn a_link_under_south_on_interest_is_told_what_its_south_peer_asked_for() {
        let mut keys = LinkKeys::of_form(KeyWireForm::Declared).on_interest(2);
        assert!(keys.keeps_key_interests());
        assert!(keys.declares_on_use());
        assert_eq!(keys.key_wire("lab/rig", false), KeyWire::Literal);
        assert!(
            keys.asked_for("lab/rig", false),
            "a peer north of this node or beside it is told every key"
        );
        assert!(!keys.asked_for("lab/rig", true), "nothing was asked");
        assert!(keys.note_key_interest(KeyInterest::Asks {
            id: 1,
            key: Some("lab/*"),
        }));
        assert!(keys.asked_for("lab/rig", true));
        assert!(!keys.asked_for("other/rig", true));
        assert!(keys.note_key_interest(KeyInterest::Asks { id: 2, key: None }));
        assert!(
            keys.asked_for("other/rig", true),
            "an Interest with no key asks for every key"
        );
        assert!(
            !keys.note_key_interest(KeyInterest::Asks {
                id: 3,
                key: Some("x/y"),
            }),
            "one past the bound is not kept"
        );
        assert!(!keys.note_key_interest(KeyInterest::Ends(2)));
        assert!(
            !keys.asked_for("other/rig", true),
            "an ended Interest asks for nothing"
        );
        assert!(
            !keys.asked_for("x/y", true),
            "the Interest past the bound was not kept"
        );
        assert!(
            keys.note_key_interest(KeyInterest::Asks {
                id: 1,
                key: Some("other/**"),
            }),
            "asked again under its id"
        );
        assert!(
            !keys.asked_for("lab/rig", true),
            "the Interest asked again stands in place of the one kept"
        );
        assert!(keys.asked_for("other/rig", true));
        assert!(
            keys.note_key_interest(KeyInterest::Asks {
                id: 3,
                key: Some("x/y"),
            }),
            "room again once an Interest ended"
        );

        let mut on_use = LinkKeys::of_form(KeyWireForm::OnUse).on_interest(2);
        assert!(
            !on_use.keeps_key_interests(),
            "CONTROL: a link of another form keeps no Interest"
        );
        assert!(!on_use.note_key_interest(KeyInterest::Asks { id: 1, key: None }));
        assert!(on_use.asked_for("lab/rig", true));
        let declared = LinkKeys::of_form(KeyWireForm::Declared);
        assert!(!declared.declares_on_use(), "CONTROL: every-link");
        assert!(declared.asked_for("lab/rig", true));
    }

    /// A build that carries `on-use` opens under it, for the session and for an endpoint, with or
    /// without a dictionary, and its forms say so. Turned red by an open that refuses it, or by
    /// forms that hide a link under it from the engine that refuses it.
    #[cfg(feature = "keyexpr-declare-on-use")]
    #[test]
    fn a_build_that_carries_on_use_opens_under_it() {
        const AT: &str = "tcp/192.0.2.7:7447";
        assert_eq!(key_wire_form_named("on-use"), Some(KeyWireForm::OnUse));
        assert!(form_in_domain(KeyWireForm::OnUse));
        assert_eq!(check_open(KeyWireForm::OnUse, false), Ok(()));
        let mut at_open = KeyIdsAtOpen::default();
        let session = at_open
            .forms(KeyWireForm::OnUse, ROWS.into_iter())
            .expect("the session's form");
        assert!(session.declares_on_use());
        at_open
            .set_link(AT, KeyWireForm::OnUse)
            .expect("the heap has room");
        let forms = at_open
            .forms(KeyWireForm::Declared, ROWS.into_iter())
            .expect("an endpoint's form");
        assert_eq!(forms.form_of(Some(AT_STATED)), KeyWireForm::OnUse);
        assert!(forms.declares_on_use());
        assert!(
            !LinkKeyForms::session_only(KeyWireForm::Declared).declares_on_use(),
            "CONTROL: no form is `on-use`"
        );
    }

    /// A build of the forms without `on-use` refuses it by name, for the session and for an
    /// endpoint, and a document's statement of it for an endpoint is outside the domain. Turned
    /// red by a build that opens under a form it cannot carry out.
    #[cfg(not(feature = "keyexpr-declare-on-use"))]
    #[test]
    fn a_build_without_on_use_refuses_it_by_name() {
        const AT: &str = "tcp/192.0.2.7:7447";
        assert_eq!(key_wire_form_named("on-use"), Some(KeyWireForm::OnUse));
        assert!(!form_in_domain(KeyWireForm::OnUse));
        assert!(
            form_in_domain(KeyWireForm::Literal),
            "CONTROL: another form"
        );
        assert_eq!(
            check_open(KeyWireForm::OnUse, false),
            Err(KeyIdsRefused::OnUseNotCarried)
        );
        let mut at_open = KeyIdsAtOpen::default();
        assert_eq!(
            at_open.forms(KeyWireForm::OnUse, ROWS.into_iter()),
            Err(KeyIdsRefused::OnUseNotCarried),
            "the session's form"
        );
        at_open
            .set_link(AT, KeyWireForm::OnUse)
            .expect("the heap has room");
        assert_eq!(
            at_open.forms(KeyWireForm::Declared, ROWS.into_iter()),
            Err(KeyIdsRefused::OnUseNotCarried),
            "an endpoint's form"
        );
        assert!(
            LinkKeyForms::session_only(KeyWireForm::OnUse).declares_on_use(),
            "forms not checked still name the form, for the engine that refuses it"
        );
    }

    /// A build of the forms alone reads a document's endpoints and refuses its dictionary by name,
    /// the tree reader and the reader with no tree alike. Turned red by a build that reads the
    /// dictionary it cannot hold, or that refuses the endpoints with it.
    #[cfg(not(feature = "shared-key-ids"))]
    #[test]
    fn a_build_of_the_forms_alone_reads_the_links_and_refuses_the_dictionary() {
        use crate::json5::parse;
        use crate::policy_document::statements_from_json5;
        use alloc::string::ToString;
        use alloc::vec;

        let links = r#"{ links: [ { locator: "tcp/192.0.2.7:7447", form: "literal" } ] }"#;
        let tree =
            parse(&alloc::format!(r#"{{ zext: {{ "key-ids": {links} }} }}"#)).expect("JSON5");
        assert_eq!(
            statements_from_json5(&tree).expect("well formed").key_ids,
            KeyIdsAtOpen {
                holders: Default::default(),
                links: vec![("tcp/192.0.2.7:7447".to_string(), KeyWireForm::Literal)],
            }
        );
        let mut lex = Lexer::new(links);
        assert_eq!(
            read_member_in(
                &mut lex,
                8,
                DictionaryReading::of(links, None),
                form_in_domain
            )
            .map(|read| read.links),
            Ok(vec![(
                "tcp/192.0.2.7:7447".to_string(),
                KeyWireForm::Literal
            )])
        );

        let dictionary = r#"{ dictionary: [ { id: 40, key: "lab/rig" } ] }"#;
        let tree = parse(&alloc::format!(
            r#"{{ zext: {{ "key-ids": {dictionary} }} }}"#
        ))
        .expect("JSON5");
        let refusals = statements_from_json5(&tree).expect_err("the dictionary is refused");
        let reasons: Vec<_> = refusals.iter().map(|refusal| refusal.reason).collect();
        assert_eq!(
            reasons,
            vec![Reason::KeyIds(KeyIdsReason::DictionaryNotInBuild)]
        );
        let mut lex = Lexer::new(dictionary);
        assert_eq!(
            read_member_in(
                &mut lex,
                8,
                DictionaryReading::of(dictionary, None),
                form_in_domain
            ),
            Err(Refused::Value)
        );
    }
}

// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The key expressions a session declared, each by the id it gave it: the session's own id
//! space, the one a received message names with `M=0` and a sent one with `M=1`
//! ([`OwnMappingSpace`]).
//!
//! One fact with one owner. A session that declares through one link (the AP engine's) keeps the
//! table on that link and records each declaration as the link sends it (`LinkKeyexprs::Held`).
//! A session of several links (the cooperative engine's) keeps one table for all of them, and its
//! links keep none and read none (`LinkKeyexprs::Session`): every link is told the same
//! declarations under the same ids, so a table per link would be a copy of the session's, and a
//! link that read the session's would reach into the session from under its send. Such a
//! session names each key it sends itself (`crate::named_key::NamedKey`), and reads a peer's
//! `M=0` key from its own tables. A build whose engine is such a session's names
//! `session-keeps-keyexprs`, and its links have no table to keep (`LinkKeyexprs::Held` is not
//! compiled).
//!
//! The table is written over a storage policy ([`Storage`]): the growable policy's rows are a
//! hash map of strings, the fixed and the lent policies' are bounded at
//! [`caps::MAX_DECLARED_KEYEXPRS`], and the lent policy's keys are blocks of the session's key
//! arena ([`KeyRef`](crate::key_arena::KeyRef)), so a row is a few words whatever its key's length.
//!
//! [`OwnMappingSpace`]: crate::wireexpr_resolve::OwnMappingSpace
//! [`Storage`]: crate::bounded::Storage

#[cfg(feature = "alloc")]
use alloc::string::String;

use crate::bounded::{CapacityFull, KeyBacking, KeyMaker, KeyUnkept, Profile, Storage};
use crate::caps;
use crate::id_map::{KeyText, PeerIds};
use crate::row_pool::PeerSlot;
use crate::wire_id::ExprId;
use crate::wireexpr_resolve::{KeyexprOut, OwnMappingSpace};

/// `$table`, the `ids` of a [`DeclaredKeyexprs`], lent `$keys`, its `keys`, by the
/// [`PeerIds`] operation `$lend` and the arguments after the slot: the one place the table is
/// lent.
macro_rules! lent_ids {
    ($table:expr, $keys:expr, $lend:ident $(, $arg:expr)*) => {
        // SAFETY: nothing attaches the table to a space (this type hands it none), so where its
        // rows would lie in one (the lent policy with `peer-row-pools`) its head names no row and
        // reads none in whatever space the keys name for any slot; every other policy keeps the
        // rows in the table itself and lends it nothing.
        unsafe { PeerIds::$lend($table, $keys, PeerSlot::Aliases $(, $arg)*) }
    };
}

/// The key expressions a session declared, by the id it gave each, in the storage policy `P`.
pub struct DeclaredKeyexprs<P: Storage = Profile> {
    ids: <P as Storage>::Ids<KeyText<P>, { caps::MAX_DECLARED_KEYEXPRS }>,
    keys: P::Keys,
}

/// Why a declaration was not recorded ([`DeclaredKeyexprs::record`]). Nothing of it was kept and
/// the table holds what it held.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum KeyexprUnrecorded {
    /// The key was not kept: longer than a row holds, or no room is left where the policy keeps
    /// its keys.
    Key(KeyUnkept),
    /// The table holds as many ids as its policy allows, and the id is a new one.
    TableFull,
}

impl<P: Storage> Default for DeclaredKeyexprs<P> {
    fn default() -> Self {
        Self::keeping_keys_in(P::Keys::default())
    }
}

impl<P: Storage> DeclaredKeyexprs<P> {
    /// An empty table whose rows keep their keys in `keys`: the session's key arena on the lent
    /// policy, nothing on the policies whose key is its own text.
    pub fn keeping_keys_in(keys: P::Keys) -> Self {
        Self {
            ids: Default::default(),
            keys,
        }
    }

    /// Record that the session declared `literal` under `id`. An id already recorded is bound to
    /// `literal` in its place, as a peer that is told an id again takes the later key.
    pub fn record(&mut self, id: ExprId, literal: &str) -> Result<(), KeyexprUnrecorded> {
        let key = self.keys.key(literal).map_err(KeyexprUnrecorded::Key)?;
        match lent_ids!(
            &mut self.ids,
            &self.keys,
            bind_lent,
            u64::from(id),
            key,
            |_| true
        ) {
            Ok(_) => Ok(()),
            Err(CapacityFull(_)) => Err(KeyexprUnrecorded::TableFull),
        }
    }

    /// Forget the declaration under `id`: whether there was one. Its key is let go of with it.
    pub fn forget(&mut self, id: ExprId) -> bool {
        lent_ids!(&mut self.ids, &self.keys, unbind_lent, u64::from(id)).is_some()
    }

    /// The key expression the session declared under `id`.
    pub fn literal(&self, id: ExprId) -> Option<&str> {
        lent_ids!(&self.ids, &self.keys, find_lent, u64::from(id)).map(|key| key.as_str())
    }

    /// How many declarations are recorded.
    pub fn len(&self) -> usize {
        lent_ids!(&self.ids, &self.keys, count_lent)
    }

    /// Whether none is.
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }
}

impl<P: Storage> OwnMappingSpace for DeclaredKeyexprs<P> {
    #[cfg(feature = "alloc")]
    fn resolve_own_mapping(&self, id: ExprId) -> Option<String> {
        self.literal(id).map(String::from)
    }

    // The literal goes from the row into the caller's buffer, with no `String` in between.
    fn append_own_mapping(
        &self,
        id: ExprId,
        out: &mut KeyexprOut<'_>,
    ) -> Option<Result<(), CapacityFull<()>>> {
        self.literal(id).map(|literal| out.push_str(literal))
    }
}

/// Whether the engine this build links keeps the key expressions its sessions declared on the
/// session itself, for every link (`session-keeps-keyexprs`), so that no link keeps a table of
/// them. A constant beside the `cfg`, so an engine whose links keep the table refuses at build time
/// a graph that unified the selector into it.
pub const SESSION_KEEPS_KEYEXPRS: bool = cfg!(feature = "session-keeps-keyexprs");

/// The ids of the session's key expression declarations a link's peer was told: each from the
/// frame the link sent it in until the link sent its retraction or was let go of, as a peer holds
/// a declaration only from the frame that carried it. What a message on the link may name a key
/// by, and a retraction is owed for. One record per link whatever names the keys: the link that
/// keeps the session's table (`LinkKeyexprs::Held`) and a link under `on-use`, told each
/// declaration at its first use (`keyexpr-declare-on-use`).
///
/// Its rows are the policy's of the table it follows: a link whose session keeps the table holds
/// them in itself, as many as the session declares at once, so they are taken with the link and a
/// declaration told takes no memory; beside a table that grows they grow with it.
#[cfg(all(
    feature = "alloc",
    feature = "session-unicast",
    any(
        not(feature = "session-keeps-keyexprs"),
        feature = "keyexpr-declare-on-use"
    )
))]
#[derive(Debug, Default)]
pub(crate) struct ToldIds(
    crate::bounded::BoundedVec<ExprId, { caps::MAX_DECLARED_KEYEXPRS }, ToldRows>,
);

/// The policy of a [`ToldIds`]' rows.
#[cfg(all(
    feature = "alloc",
    feature = "session-unicast",
    feature = "session-keeps-keyexprs",
    feature = "keyexpr-declare-on-use"
))]
type ToldRows = crate::bounded::Static;
/// The policy of a [`ToldIds`]' rows.
#[cfg(all(
    feature = "alloc",
    feature = "session-unicast",
    not(feature = "session-keeps-keyexprs")
))]
type ToldRows = crate::bounded::Heap;

#[cfg(all(
    feature = "alloc",
    feature = "session-unicast",
    any(
        not(feature = "session-keeps-keyexprs"),
        feature = "keyexpr-declare-on-use"
    )
))]
impl ToldIds {
    /// The link sent the declaration under `id`: told once, however often it is sent again. One
    /// past the last row is not noted, and its key goes whole on: a send that would declare it asks
    /// [`Self::has_room`] first.
    #[cfg(feature = "declare-keyexpr")]
    fn note(&mut self, id: ExprId) {
        if !self.holds(id) {
            let _ = self.0.push(id);
        }
    }

    /// Whether a declaration sent now can be noted.
    #[cfg(feature = "keyexpr-declare-on-use")]
    fn has_room(&mut self) -> bool {
        self.0.make_room()
    }

    /// The link sent the retraction of `id`: the peer holds it no more.
    #[cfg(all(feature = "declare-keyexpr", feature = "declare-undeclare"))]
    fn forget(&mut self, id: ExprId) {
        if let Some(at) = self.0.iter().position(|told| *told == id) {
            let _ = self.0.take(at);
        }
    }

    /// Whether the link's peer holds the declaration under `id`.
    fn holds(&self, id: ExprId) -> bool {
        self.0.contains(&id)
    }
}

/// Where one link reads the key expressions its session declared.
#[cfg(all(feature = "alloc", feature = "session-unicast"))]
pub(crate) enum LinkKeyexprs {
    /// The link keeps them, recorded as it sends each declaration and forgotten as it sends each
    /// retraction: the session declares through this link alone. Not in a build whose engine
    /// keeps them on the session (`session-keeps-keyexprs`), where no link would ever hold one
    /// and the growable table would be carried for nothing. The table outlives a link, for the
    /// replay on the next one; what that link's peer was told is `told`.
    #[cfg(not(feature = "session-keeps-keyexprs"))]
    Held {
        keys: DeclaredKeyexprs<crate::bounded::Heap>,
        told: ToldIds,
    },
    /// The session keeps them for every link it has and records them itself; the link records
    /// nothing and reads nothing of them, and keeps what its peer was told only where a
    /// declaration is told at its first use, which differs from link to link.
    Session {
        #[cfg(feature = "keyexpr-declare-on-use")]
        told: ToldIds,
    },
}

#[cfg(all(feature = "alloc", feature = "session-unicast"))]
impl LinkKeyexprs {
    /// What a new link reads: its own table, where the session declares through it alone, or
    /// none, in a build whose engine keeps the table on the session.
    pub(crate) fn new() -> Self {
        #[cfg(not(feature = "session-keeps-keyexprs"))]
        {
            Self::Held {
                keys: DeclaredKeyexprs::default(),
                told: ToldIds::default(),
            }
        }
        #[cfg(feature = "session-keeps-keyexprs")]
        {
            Self::kept_by_session()
        }
    }

    /// What a link reads whose session keeps the table for every link it has: no table, and
    /// nothing told yet where a declaration is told at its first use.
    pub(crate) fn kept_by_session() -> Self {
        Self::Session {
            #[cfg(feature = "keyexpr-declare-on-use")]
            told: ToldIds::default(),
        }
    }

    /// The link sent a declaration of `literal` under `id`.
    #[cfg(feature = "declare-keyexpr")]
    pub(crate) fn sent_declaration(&mut self, id: ExprId, literal: &str) {
        match self {
            // The growable policy refuses no key and no row.
            #[cfg(not(feature = "session-keeps-keyexprs"))]
            Self::Held { keys, .. } => {
                let _ = keys.record(id, literal);
            }
            Self::Session { .. } => {
                let _ = (id, literal);
            }
        }
    }

    /// Leave the table to the session, which keeps it for every link it has: what the link kept
    /// until then is let go of.
    pub(crate) fn leave_to_session(&mut self) {
        match self {
            #[cfg(not(feature = "session-keeps-keyexprs"))]
            Self::Held { .. } => *self = Self::kept_by_session(),
            Self::Session {
                #[cfg(feature = "keyexpr-declare-on-use")]
                told,
            } => {
                #[cfg(feature = "keyexpr-declare-on-use")]
                told.0.clear();
            }
        }
    }

    /// The link sent the frame of the declaration under `id`: its peer holds it from now on.
    #[cfg(all(
        feature = "declare-keyexpr",
        any(
            not(feature = "session-keeps-keyexprs"),
            feature = "keyexpr-declare-on-use"
        )
    ))]
    pub(crate) fn told_declaration(&mut self, id: ExprId) {
        match self {
            #[cfg(not(feature = "session-keeps-keyexprs"))]
            Self::Held { told, .. } => told.note(id),
            #[cfg(feature = "keyexpr-declare-on-use")]
            Self::Session { told } => told.note(id),
            #[cfg(not(feature = "keyexpr-declare-on-use"))]
            Self::Session {} => {
                let _ = id;
            }
        }
    }

    /// The link sent the retraction of the declaration under `id`.
    #[cfg(all(feature = "declare-keyexpr", feature = "declare-undeclare"))]
    pub(crate) fn sent_retraction(&mut self, id: ExprId) {
        match self {
            #[cfg(not(feature = "session-keeps-keyexprs"))]
            Self::Held { keys, told } => {
                keys.forget(id);
                told.forget(id);
            }
            #[cfg(feature = "keyexpr-declare-on-use")]
            Self::Session { told } => told.forget(id),
            #[cfg(not(feature = "keyexpr-declare-on-use"))]
            Self::Session {} => {
                let _ = id;
            }
        }
    }

    /// The link is let go of: the peer of the next one was told nothing yet. The table stays, for
    /// the replay that tells it.
    #[cfg(feature = "session-reconnect")]
    pub(crate) fn reopened(&mut self) {
        match self {
            #[cfg(not(feature = "session-keeps-keyexprs"))]
            Self::Held { told, .. } => told.0.clear(),
            #[cfg(feature = "keyexpr-declare-on-use")]
            Self::Session { told } => told.0.clear(),
            #[cfg(not(feature = "keyexpr-declare-on-use"))]
            Self::Session {} => {}
        }
    }

    /// Whether the link's peer was told the declaration under `id`
    /// ([`Self::told_declaration`]).
    #[cfg(feature = "keyexpr-declare-on-use")]
    pub(crate) fn was_told(&self, id: ExprId) -> bool {
        match self {
            #[cfg(not(feature = "session-keeps-keyexprs"))]
            Self::Held { told, .. } => told.holds(id),
            Self::Session { told } => told.holds(id),
        }
    }

    /// Whether a declaration sent to the link's peer now can be noted as told
    /// ([`Self::told_declaration`]): one that cannot is not sent, as its retraction would be owed
    /// to a peer the link does not know holds it.
    #[cfg(feature = "keyexpr-declare-on-use")]
    pub(crate) fn can_tell(&mut self) -> bool {
        match self {
            #[cfg(not(feature = "session-keeps-keyexprs"))]
            Self::Held { told, .. } => told.has_room(),
            Self::Session { told } => told.has_room(),
        }
    }

    /// The link's table where its peer was told the declaration under `id`, which a message may
    /// then name a key by; none otherwise, nor where the session keeps the table.
    pub(crate) fn told_space(&self, id: ExprId) -> Option<&dyn OwnMappingSpace> {
        match self {
            #[cfg(not(feature = "session-keeps-keyexprs"))]
            Self::Held { keys, told } if told.holds(id) => Some(keys),
            _ => {
                let _ = id;
                None
            }
        }
    }

    /// The table the link keeps, when it keeps one.
    pub(crate) fn held(&self) -> Option<&DeclaredKeyexprs<crate::bounded::Heap>> {
        match self {
            #[cfg(not(feature = "session-keeps-keyexprs"))]
            Self::Held { keys, .. } => Some(keys),
            Self::Session { .. } => None,
        }
    }

    /// The space the link reads: its own table, or none where the session keeps the table.
    pub(crate) fn space(&self) -> Option<&dyn OwnMappingSpace> {
        match self {
            #[cfg(not(feature = "session-keeps-keyexprs"))]
            Self::Held { keys, .. } => Some(keys),
            Self::Session { .. } => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::wireexpr_resolve::KeyexprBuf;

    /// The table of fixed rows.
    type Fixed = DeclaredKeyexprs<crate::bounded::Static>;
    crate::zero_empty!(Fixed { ids, keys });

    /// A declaration is read back by its id, a second one under the same id takes its place, and
    /// a forgotten one reads nothing, on the growable policy and on the fixed one alike.
    fn records_reads_and_forgets<P: Storage>(table: &mut DeclaredKeyexprs<P>) {
        assert!(table.is_empty());
        assert_eq!(table.record(7, "home/a"), Ok(()));
        assert_eq!(table.record(8, "home/b"), Ok(()));
        assert_eq!(table.literal(7), Some("home/a"));
        assert_eq!(table.literal(9), None, "an id never declared");
        assert_eq!(table.record(7, "home/c"), Ok(()));
        assert_eq!(
            table.literal(7),
            Some("home/c"),
            "the later key takes the id"
        );
        assert_eq!(table.len(), 2);
        assert!(table.forget(7));
        assert!(!table.forget(7), "forgotten once");
        assert_eq!(table.literal(7), None);
        assert_eq!(table.literal(8), Some("home/b"));
    }

    #[cfg(feature = "alloc")]
    #[test]
    fn the_growable_table_records_reads_and_forgets() {
        records_reads_and_forgets(&mut DeclaredKeyexprs::<crate::bounded::Heap>::default());
    }

    #[test]
    fn the_fixed_table_records_reads_and_forgets() {
        records_reads_and_forgets(&mut *crate::bounded::boxed_empty::<Fixed>());
    }

    /// The fixed table refuses a new id past `MAX_DECLARED_KEYEXPRS`, and a key longer than a row
    /// holds, keeping what it held; an id it holds is rebound without room.
    #[test]
    fn the_fixed_table_refuses_past_its_rows_and_its_key() {
        let mut table = crate::bounded::boxed_empty::<Fixed>();
        let ids =
            ExprId::try_from(caps::MAX_DECLARED_KEYEXPRS).expect("the build's rows fit an id");
        for id in 1..=ids {
            assert_eq!(table.record(id, "k"), Ok(()), "id {id} fits");
        }
        assert_eq!(
            table.record(ids + 1, "k"),
            Err(KeyexprUnrecorded::TableFull)
        );
        assert_eq!(table.record(1, "again"), Ok(()), "a held id needs no row");
        assert_eq!(table.len(), caps::MAX_DECLARED_KEYEXPRS);
        let long = "k".repeat(caps::MAX_KEYEXPR_BYTES + 1);
        assert_eq!(
            table.record(1, &long),
            Err(KeyexprUnrecorded::Key(KeyUnkept::TooLong))
        );
        assert_eq!(
            table.literal(1),
            Some("again"),
            "a refused key changes nothing"
        );
    }

    /// The table answers as the session's own space: an id it holds is appended to the
    /// resolver's buffer, one it does not is no answer.
    #[test]
    fn the_table_is_the_own_space() {
        let mut table = crate::bounded::boxed_empty::<Fixed>();
        assert_eq!(table.record(3, "demo/x"), Ok(()));
        let mut out = KeyexprBuf::default();
        assert!(matches!(
            table.append_own_mapping(3, &mut (&mut out).into()),
            Some(Ok(()))
        ));
        assert_eq!(&*out, "demo/x");
        assert!(table
            .append_own_mapping(4, &mut (&mut out).into())
            .is_none());
    }

    /// A link that keeps its table records what it sends and forgets what it retracts; a link
    /// whose session keeps the table records nothing and reads the session's.
    #[cfg(all(
        feature = "session-unicast",
        feature = "declare-keyexpr",
        feature = "declare-undeclare",
        not(feature = "session-keeps-keyexprs")
    ))]
    #[test]
    fn a_link_records_only_where_it_keeps_the_table() {
        let mut held = LinkKeyexprs::new();
        held.sent_declaration(5, "home/temp");
        assert_eq!(held.held().and_then(|t| t.literal(5)), Some("home/temp"));
        let mut out = KeyexprBuf::default();
        assert!(matches!(
            held.space()
                .and_then(|space| space.append_own_mapping(5, &mut (&mut out).into())),
            Some(Ok(()))
        ));
        held.sent_retraction(5);
        assert_eq!(held.held().and_then(|t| t.literal(5)), None);

        // A link whose session keeps the table records nothing it sends and reads nothing.
        let mut kept = LinkKeyexprs::kept_by_session();
        kept.sent_declaration(9, "home/link");
        assert!(kept.held().is_none(), "the link keeps no table");
        assert!(kept.space().is_none(), "nor reads the session's");
        kept.sent_retraction(9);
        assert!(kept.held().is_none());
    }

    /// A link names a key by a declaration only once its frame went, one at a time: a declaration
    /// recorded and not yet sent, one of a link let go of, and one retracted name nothing, while
    /// every one recorded still resolves. Turned red by `told_space` read as `space` is, or by a
    /// told record that a new link or a retraction keeps.
    #[cfg(all(
        feature = "session-unicast",
        feature = "declare-keyexpr",
        feature = "declare-undeclare",
        feature = "session-reconnect",
        not(feature = "session-keeps-keyexprs")
    ))]
    #[test]
    fn a_link_names_a_declaration_only_its_peer_was_sent() {
        let mut link = LinkKeyexprs::new();
        link.sent_declaration(5, "home/temp");
        link.sent_declaration(6, "home/rest");
        assert!(link.told_space(5).is_none(), "recorded, its frame not sent");
        link.told_declaration(5);
        link.told_declaration(5);
        assert!(link.told_space(5).is_some(), "CONTROL: told as it was sent");
        assert!(link.told_space(6).is_none(), "each id on its own");
        link.reopened();
        assert!(
            link.told_space(5).is_none(),
            "the next link's peer was told nothing"
        );
        assert_eq!(link.held().and_then(|t| t.literal(5)), Some("home/temp"));
        assert!(link.space().is_some(), "a received key still resolves");
        link.told_declaration(5);
        link.sent_retraction(5);
        assert!(link.told_space(5).is_none(), "a retraction it was sent");
    }

    /// A link under `on-use` holds what its peer was told whoever keeps the table: none before a
    /// first send, a declaration told twice is one, its retraction forgets it, and a new link starts
    /// with none. Turned red by a told record kept apart from the link's declarations.
    #[cfg(all(
        feature = "session-unicast",
        feature = "declare-keyexpr",
        feature = "declare-undeclare",
        feature = "keyexpr-declare-on-use",
        feature = "session-reconnect"
    ))]
    #[test]
    fn a_link_holds_each_declaration_it_told_until_its_retraction() {
        let mut link = LinkKeyexprs::new();
        assert!(!link.was_told(7), "nothing is told before a first send");
        link.told_declaration(7);
        link.told_declaration(7);
        assert!(link.was_told(7));
        assert!(!link.was_told(9));
        link.sent_retraction(7);
        assert!(
            !link.was_told(7),
            "a retracted declaration is told again at its next use"
        );
        link.told_declaration(7);
        link.reopened();
        assert!(!link.was_told(7), "a new link was told nothing");
    }

    /// A link whose session keeps the table has a row for each declaration the session may hold at
    /// once, in the link itself, so noting one takes no memory: one past the last is not noted and
    /// cannot be told, and a retraction frees a row. Turned red by a told list kept behind a pointer,
    /// one past its rows said told, or a full list that says it can tell another.
    #[cfg(all(
        feature = "session-unicast",
        feature = "session-keeps-keyexprs",
        feature = "declare-keyexpr",
        feature = "declare-undeclare",
        feature = "keyexpr-declare-on-use"
    ))]
    #[test]
    fn a_link_of_a_session_that_keeps_the_table_holds_its_told_ids_in_itself() {
        let rows = caps::MAX_DECLARED_KEYEXPRS;
        assert!(core::mem::size_of::<LinkKeyexprs>() >= rows * core::mem::size_of::<ExprId>());
        let last = ExprId::try_from(rows).expect("the build's rows fit an id");
        let mut link = LinkKeyexprs::new();
        for id in 1..=last {
            assert!(link.can_tell(), "a row for id {id}");
            link.told_declaration(id);
        }
        assert!((1..=last).all(|id| link.was_told(id)));
        assert!(!link.can_tell());
        link.told_declaration(last + 1);
        assert!(!link.was_told(last + 1), "past the last row");
        link.sent_retraction(1);
        assert!(link.can_tell(), "a retraction frees a row");
        link.leave_to_session();
        assert!((1..=last).all(|id| !link.was_told(id)));
    }

    /// A new link keeps a table of what it declares unless the engine of the build keeps the
    /// table on the session; the default build is the control, whose link records.
    #[cfg(all(feature = "session-unicast", feature = "declare-keyexpr"))]
    #[test]
    fn a_new_link_keeps_a_table_unless_its_session_does() {
        let mut link = LinkKeyexprs::new();
        link.sent_declaration(5, "home/temp");
        assert_eq!(
            link.held().and_then(|t| t.literal(5)).is_some(),
            !SESSION_KEEPS_KEYEXPRS,
            "a link records exactly where its session does not"
        );
        assert_eq!(link.space().is_some(), !SESSION_KEEPS_KEYEXPRS);
    }

    /// In a build whose engine keeps the declared keys on the session, a link holds no table at
    /// all: the type has no room for one, and what the link is told to record is dropped.
    #[cfg(all(
        feature = "session-unicast",
        feature = "declare-keyexpr",
        feature = "declare-undeclare",
        feature = "session-keeps-keyexprs",
        not(feature = "keyexpr-declare-on-use")
    ))]
    #[test]
    fn a_link_keeps_no_table_where_the_session_keeps_it() {
        assert_eq!(
            core::mem::size_of::<LinkKeyexprs>(),
            0,
            "no room for a table"
        );
        let mut link = LinkKeyexprs::new();
        link.sent_declaration(5, "home/temp");
        assert!(link.held().is_none(), "the link keeps no table");
        assert!(link.space().is_none(), "nor reads one");
        link.sent_retraction(5);
        assert!(link.held().is_none());
    }
}

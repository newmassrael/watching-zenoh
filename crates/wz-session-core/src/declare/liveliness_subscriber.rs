// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! `LivelinessSubscriberRegistry` — application-layer registry that
//! tracks the local liveliness subscribers wz has declared on this
//! session and routes inbound `Declare(DeclToken|UndeclToken)` records
//! to their keyexpr-matched callbacks. The application surface
//! mirrors zenoh-pico's `z_liveliness_declare_subscriber` /
//! `z_liveliness_undeclare_subscriber` pair
//! (`vendor/zenoh-pico/src/net/liveliness.c:220-235`).
//!
//! ## Position in the dispatch stack
//!
//! This registry sits alongside [`crate::declare::liveliness::LivelinessRegistry`]
//! but plays a distinct role:
//!
//! | Registry                         | What it observes                | Lifetime model              |
//! |----------------------------------|---------------------------------|-----------------------------|
//! | `LivelinessRegistry`             | EVERY peer `Decl*Token` record  | callback-only (no slot id)  |
//! | [`LivelinessSubscriberRegistry`] | peer `Decl*Token` matching MY   | per-subscriber slot + RAII  |
//! |                                  | declared keyexpr pattern        |                             |
//!
//! Both registries receive the same inbound dispatch (an
//! `crate::observer::ApplicationLayerObserver::dispatch_event` call
//! fans the `IterationEvent` into each). They are not chained —
//! installing a subscriber here does NOT install an
//! `on_token_declared` on the sibling `LivelinessRegistry`.
//! Applications that want "every peer's liveliness signal regardless
//! of keyexpr" register on `LivelinessRegistry`; applications that
//! want "the peer's tokens that match keyexpr X" register here.
//!
//! ## Lifetime: keyexpr → callback per subscriber
//!
//! Unlike `LivelinessRegistry` (callback-only, no per-callback
//! state), each subscriber here owns a slot keyed by the
//! `interest_id` allocated through
//! `crate::session_glue::SessionLinkActions::alloc_next_interest_id`.
//! The slot carries:
//!
//! * the subscriber's keyexpr `pattern` (R311gb Track 2 — one
//!   [`crate::bounded::BoundedString`]; matching splits it into a stack
//!   chunk view at dispatch with no heap, and the same buffer serves the
//!   introspection / debug `keyexpr` accessor);
//! * the user-supplied [`LivelinessSampleSink`];
//! * `history` flag — `true` when the subscriber requested current +
//!   future replay (CURRENT bit on the outbound Interest); the
//!   responder's inbound `Declare(DeclFinal)` (carrying our
//!   `interest_id`) flips `history_complete` to `true` (R311xx);
//! * `history_complete` — observable via
//!   [`LivelinessSubscriberTable::history_complete`] so an integration test can await
//!   replay completion.
//!
//! The RAII handle (R280 `crate::session::LivelinessSubscriber`)
//! holds the `interest_id` and on `Drop` triggers
//! [`LivelinessSubscriberTable::unregister`] + an outbound `InterestFinal`.
//!
//! ## peer_token_table — UndeclToken keyexpr resolution
//!
//! `Declare(DeclToken)` carries `(token_id, keyexpr)`; the inbound
//! dispatch resolves the keyexpr via the shared peer keyexpr table
//! and matches it against every subscriber slot. The registry
//! remembers the `(token_id → resolved keyexpr)` pair locally so a
//! subsequent `Declare(UndeclToken)` — which carries only `token_id`,
//! per zenoh-pico's `_z_undecl_encode` shape at
//! `vendor/zenoh-pico/src/protocol/codec/declarations.c:128-130` — can
//! be projected back into the same keyexpr and fanned to the same
//! set of matching subscribers as a `LivelinessSampleKind::Delete`
//! sample.
//!
//! This table is registry-local because the peer's declaration set
//! is not held anywhere else in wz (the existing
//! `LivelinessRegistry` is callback-only with no state); maintaining
//! it here keeps the cross-registry coupling at zero and matches
//! zenoh-pico's `_z_session_t._remote_tokens` table sized per session.

// R311gb (Track 2) — the `alloc` wire side holds the `peer_token_table`
// token→keyexpr table + dispatch params; the no-alloc control plane stores
// slots in a `BoundedVec` (each slot's pattern in a `BoundedString`) and fires
// the borrowed `LivelinessSample` view. The table is the peer's remote declarations of the token
// kind: a map on the growable backing and a bounded table on the fixed one.
#[cfg(all(feature = "codec-declare", feature = "alloc"))]
use crate::transport_profile::owned::DeclareOwnedVariant;
#[cfg(all(feature = "codec-declare", feature = "storage-profile"))]
use wz_codecs::declare::DeclareViewVariant as DeclareVariant;

#[cfg(feature = "storage-profile")]
use super::remote::DeclKind;
#[cfg(all(feature = "codec-declare", feature = "storage-profile"))]
use super::remote::{Audience, DeclareCame};
use super::remote::{RemoteDeclPeer, RemoteTokens};
use crate::bounded::{BoundedVec, KeyMaker, KeyUnkept, Profile, SeqsGrow, Storage};
#[cfg(all(
    feature = "session-multicast",
    feature = "codec-declare",
    feature = "storage-profile"
))]
use crate::wire_id::member_ids;

/// The kind a peer's token is among its remote declarations: the slot its row is lent.
#[cfg(feature = "storage-profile")]
const TOKEN: DeclKind = DeclKind::Token;

/// The last entity id handed out before a token told at once to the rows that stand is bound: a
/// caller that tells a token in the hold that binds it numbers no row, and a history read from its
/// table reads every token.
#[cfg(all(feature = "codec-declare", feature = "storage-profile"))]
const BEFORE_EVERY_ROW: crate::wire_id::EntityId = 0;
use crate::caps;
#[cfg(all(feature = "codec-declare", feature = "storage-profile"))]
use crate::declare_ext_keyexpr::ExtKeyexpr;
#[cfg(feature = "storage-profile")]
use crate::id_map::IdRead;
// Both fan paths ask INTERSECTION and never import `keyexpr_matches`: a token
// keyexpr may itself be a pattern, and reading it as a literal key would hide a
// token declared on `demo/*` from a subscriber on `demo/a`.
use crate::keyexpr_match::{keyexpr_intersects, AskedKey};
use crate::link_restriction::{FaceLink, RowLinks};
#[cfg(feature = "alloc")]
use crate::network_message::NetworkMessage;
use crate::registry_error::RegisterError;
use crate::sink::RowAccess;
#[cfg(all(feature = "codec-declare", feature = "alloc"))]
use crate::wireexpr_resolve::resolve_wireexpr_into;
#[cfg(all(feature = "codec-declare", feature = "storage-profile"))]
use crate::wireexpr_resolve::resolve_wireexpr_viewed;
#[cfg(all(feature = "codec-declare", feature = "alloc"))]
use crate::wireexpr_resolve::KeyexprBuf;
#[cfg(all(feature = "codec-declare", feature = "storage-profile"))]
use crate::wireexpr_resolve::KeyexprOut;
#[cfg(feature = "storage-profile")]
use crate::wireexpr_resolve::KeyexprRow;
// R311y739 — the two-space PAIR: `dispatch_messages` and the record dispatch name it in their
// signatures, while only the `Declare` arm inside them resolves and so carries `codec-declare`.
// A slot build that reads no Declare names it nowhere.
#[cfg(any(
    feature = "alloc",
    all(feature = "storage-profile", feature = "codec-declare")
))]
use crate::wireexpr_resolve::MappingSpaces;

// R311ek / R311gb — the pure-data sample types are codec-agnostic +
// no_std; `BoxedLivelinessSampleSink` (the heap adapter) is `alloc`-gated.
#[cfg(feature = "alloc")]
pub use crate::declare::liveliness_sample::BoxedLivelinessSampleSink;
pub use crate::declare::liveliness_sample::{
    LivelinessSample, LivelinessSampleKind, LivelinessSampleSink,
};

/// The session's own liveliness subscribers, as a peer's tokens reach them: the rows a token on a
/// key is told of, the pattern a history replay is filtered by, the one row a replay is owed to,
/// and the mark a responder's `Declare(DeclFinal)` sets. Implemented by
/// [`LivelinessSubscriberTable`] and by the session's one table set, so the token fan of one peer
/// ([`RemoteTokens`]) serves either.
pub trait LocalLivelinessSubscribers {
    /// What a matched row is told through, with the context the fan is handed
    /// ([`LivelinessDelivered`]): the row's own record of its subscriber.
    type Sink;
    /// The id the table gives a subscriber's row, which a delivery names it by.
    type RowId: Copy;

    /// Hand `deliver` each row whose pattern intersects `keyexpr` — of a historical token (an
    /// answer to a CURRENT interest), only the rows that asked for history — and whose links
    /// `admits` judges told, in the table's order: how many. `admits` is asked only of a row the
    /// pattern and the history let through; rows that keep no links are judged as
    /// [`RowLinks::ANY`].
    fn fire_matching<A, D>(
        &mut self,
        keyexpr: &str,
        historical: bool,
        admits: A,
        deliver: D,
    ) -> usize
    where
        A: FnMut(RowLinks) -> bool,
        D: FnMut(Self::RowId, RowAccess<'_, Self::Sink>),
        Self: Sized;

    /// The pattern of the subscriber whose Interest is `interest_id`.
    fn pattern_of(&self, interest_id: u64) -> Option<&str>;

    /// The subscriber whose Interest is `interest_id`, to tell one sample.
    fn row_of(&mut self, interest_id: u64) -> Option<(Self::RowId, RowAccess<'_, Self::Sink>)>;

    /// The responder ended the history of the subscriber whose Interest is `interest_id`: nothing
    /// for a table whose rows keep no such mark.
    fn mark_history_complete(&mut self, interest_id: u64) {
        let _ = interest_id;
    }

    /// The links of the subscriber whose Interest is `interest_id`: [`RowLinks::ANY`] for a table
    /// whose rows keep none, and for an id no row holds.
    fn links_of(&self, interest_id: u64) -> RowLinks {
        let _ = interest_id;
        RowLinks::ANY
    }
}

/// A table lent exclusively is told as the table, its own news rule kept: what a set of tables
/// that hands its own liveliness subscribers out as a reference
/// (`slot_observer::LivelinessTables::liveliness_mut`) lends.
impl<L: LocalLivelinessSubscribers> LocalLivelinessSubscribers for &mut L {
    type Sink = L::Sink;
    type RowId = L::RowId;

    fn fire_matching<A, D>(
        &mut self,
        keyexpr: &str,
        historical: bool,
        admits: A,
        deliver: D,
    ) -> usize
    where
        A: FnMut(RowLinks) -> bool,
        D: FnMut(Self::RowId, RowAccess<'_, Self::Sink>),
    {
        (**self).fire_matching(keyexpr, historical, admits, deliver)
    }

    fn pattern_of(&self, interest_id: u64) -> Option<&str> {
        (**self).pattern_of(interest_id)
    }

    fn row_of(&mut self, interest_id: u64) -> Option<(Self::RowId, RowAccess<'_, Self::Sink>)> {
        (**self).row_of(interest_id)
    }

    fn mark_history_complete(&mut self, interest_id: u64) {
        (**self).mark_history_complete(interest_id);
    }

    fn links_of(&self, interest_id: u64) -> RowLinks {
        (**self).links_of(interest_id)
    }
}

/// Where a peer token's news comes from, as a row judges whether it is told: whether it answers a
/// CURRENT interest, which only the rows that asked for history hear, and the link of the face it
/// came over, which the row's links must admit ([`RowLinks::admits`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct NewsFrom {
    /// Whether the news answers a CURRENT interest.
    pub historical: bool,
    /// The link of the face the news came over.
    pub face: FaceLink,
}

impl NewsFrom {
    /// Live news, not an answer to a CURRENT interest, from no face: what a fan that carries no
    /// envelope and is handed no face tells. Only a row that keeps no restriction admits it.
    pub const LIVE_UNNAMED: Self = Self {
        historical: false,
        face: FaceLink::UNNAMED,
    };
}

/// How a liveliness subscriber's row is told a sample through the context `X` the fan is handed:
/// implemented by the row's type, so a row holds its own facts and no reference to the state its
/// samples go to, as [`crate::sink::SampleDelivery`] is for a subscriber's row. An associated
/// function and not a method, so no value gains a method by an impl of it.
///
/// A row that is its own sink (`LivelinessSampleSink`) is told through the unit context `()`; a row
/// of no subscriber's callback (`()`) is told nothing, through any context.
pub trait LivelinessDelivered<X, Id>: Sized {
    /// Tell `row`, the row `id`, one sample through `cx`.
    fn tell(cx: &mut X, id: Id, row: RowAccess<'_, Self>, sample: LivelinessSample<'_>);

    /// [`Self::tell`] of a sample whose keyexpr is the whole text of `held`, a key of the
    /// session's key arena, when it is one: a context that keeps the sample past the call may hold
    /// the key's block rather than copy the key. The provided form tells it as `tell` does.
    fn tell_held(
        cx: &mut X,
        id: Id,
        row: RowAccess<'_, Self>,
        sample: LivelinessSample<'_>,
        held: Option<&crate::key_arena::KeyRef>,
    ) {
        let _ = held;
        Self::tell(cx, id, row, sample);
    }
}

impl<Row: LivelinessSampleSink, Id> LivelinessDelivered<(), Id> for Row {
    fn tell(_cx: &mut (), _id: Id, row: RowAccess<'_, Row>, sample: LivelinessSample<'_>) {
        if let Some(row) = row.held() {
            row.on_sample(sample);
        }
    }
}

/// `()` is no [`LivelinessSampleSink`], so this and the sinks' own never name the same pair.
impl<X, Id> LivelinessDelivered<X, Id> for () {
    fn tell(_cx: &mut X, _id: Id, _row: RowAccess<'_, ()>, _sample: LivelinessSample<'_>) {}
}

/// The callback of a build that keeps no liveliness subscriber: no row of it is ever made, so
/// nothing is told through it.
impl<X, Id> LivelinessDelivered<X, Id> for core::convert::Infallible {
    fn tell(_cx: &mut X, _id: Id, row: RowAccess<'_, Self>, _sample: LivelinessSample<'_>) {
        match *row.row() {}
    }
}

/// One peer token's news for the session's liveliness subscribers, taken under the tables' lock by
/// a caller that hands it to each row it reaches once the lock is let go of
/// (`RemoteTokens::take_lost` and its kin): the token's key copied whole, so nothing of the peer's
/// table is borrowed past the lock.
#[cfg(feature = "storage-profile")]
pub struct TokenNews {
    kind: LivelinessSampleKind,
    token_id: u64,
    historical: bool,
    /// Of the static policy whatever the build's profile: the news is written for each token a
    /// peer declares or retracts after the open, which takes no heap.
    key: KeyexprRow,
    /// The key where it is past that row: one more holder of what the session's key arena keeps of it,
    /// so it is read whoever lets go of the token. Given back by who hands the news
    /// ([`Self::take_long`]).
    long: crate::key_arena::LongPlace,
    /// The link of the face the token came over, which a row of a table several faces share hears
    /// it through only when its links admit it ([`RowLinks::admits`]).
    link: FaceLink,
    /// The last entity id the session handed out as the token was read ([`Self::read_after`]).
    given: crate::wire_id::EntityId,
    /// The last it had handed out as the token came ([`Self::came_after`]).
    #[cfg(wz_keeps_unmet)]
    came: crate::wire_id::EntityId,
    /// Whether the life before its node's may have said it ([`Self::said_before`]).
    #[cfg(feature = "session-multicast")]
    former: bool,
    /// Whether a row stands to hear it ([`Self::heard`]).
    heard: bool,
    /// Which of the rows it reaches are told ([`Self::audience`]).
    to: super::remote::Audience,
    /// Whether the token names an Interest ([`Self::answers`]).
    answers: bool,
    /// Whether no other row said its key ([`Self::said_alone`]).
    alone: bool,
}

#[cfg(feature = "storage-profile")]
impl Default for TokenNews {
    fn default() -> Self {
        Self {
            kind: LivelinessSampleKind::Put,
            token_id: 0,
            historical: false,
            key: KeyexprRow::new_static(),
            long: crate::key_arena::LongPlace::new(),
            link: FaceLink::UNNAMED,
            given: 0,
            #[cfg(wz_keeps_unmet)]
            came: crate::wire_id::EntityId::MAX,
            #[cfg(feature = "session-multicast")]
            former: false,
            heard: true,
            to: super::remote::Audience::EVERY,
            answers: false,
            alone: false,
        }
    }
}

#[cfg(feature = "storage-profile")]
impl TokenNews {
    /// The sample each row the token reaches is handed.
    pub fn sample(&self) -> LivelinessSample<'_> {
        LivelinessSample {
            kind: self.kind,
            keyexpr: match self.long.text() {
                Some(key) => key,
                None => self.key.as_str(),
            },
            token_id: self.token_id,
        }
    }

    /// The key held past the lock at its own length, if the news' is one, for its room to be given
    /// back under it ([`KeysLocked::give_back`](crate::key_arena::KeysLocked::give_back)): asked once
    /// the news was handed, and before it is written again.
    #[inline]
    pub fn take_long(&mut self) -> Option<crate::key_arena::LongKey> {
        self.long.take()
    }

    /// Hold the news' key, longer than its row, by `held`, the key of the session's key arena it is the
    /// text of: whether it is one.
    #[cold]
    #[inline(never)]
    fn hold_long(&mut self, held: Option<&crate::key_arena::KeyRef>) -> bool {
        crate::caps::PEER_KEYS_RUN_LONGER
            && self.long.put(held.map(crate::key_arena::LongKey::holding))
    }

    /// The news of a token read after `given`, the last entity id the session has handed out: said
    /// under the hold the token is taken in, before it is ([`crate::table_view::TableViewMut`]'s
    /// `take_token_view`), as a token bound keeps it beside its key and a history reads it by that.
    /// Unsaid, every history reads the token.
    pub fn read_after(&mut self, given: crate::wire_id::EntityId) {
        self.given = given;
    }

    /// The news of a token that came once the session had handed out the entity id `given`, and was kept
    /// until its node was known: only a subscriber declared by then, or one that asked for history,
    /// hears it. Unsaid, the token came as it is read.
    #[cfg(wz_keeps_unmet)]
    pub fn came_after(&mut self, given: crate::wire_id::EntityId) {
        self.came = given;
    }

    /// What [`Self::came_after`] said.
    #[cfg(wz_keeps_unmet)]
    pub fn came(&self) -> crate::wire_id::EntityId {
        self.came
    }

    /// Whether the life its node was in before may have said the token, as one of a group's node may have
    /// where it was not met last: a line of it that stands is sure no more than it was, and a new one
    /// ends as those of that life do ([`super::remote::Marks::FORMER`]). Said as [`Self::read_after`] is;
    /// unsaid, the life the node is in said it.
    #[cfg(feature = "session-multicast")]
    pub fn said_before(&mut self, former: bool) {
        self.former = former;
    }

    /// What of the token's declaration was said here.
    #[cfg(feature = "codec-declare")]
    fn word(&self) -> TokenWord {
        TokenWord {
            given: self.given,
            #[cfg(feature = "session-multicast")]
            former: self.former,
        }
    }

    /// Whether a liveliness subscriber stands to hear the token, said under the hold the token is
    /// taken in, before it is: with none the token is bound or let go of and leaves no news. Unsaid,
    /// one does.
    pub fn heard(&mut self, heard: bool) {
        self.heard = heard;
    }

    /// Which of the rows the token reaches are told, by what each heard of it before.
    pub fn audience(&self) -> super::remote::Audience {
        self.to
    }

    /// Have the news be told to `to`.
    fn toward(&mut self, to: super::remote::Audience) -> &mut Self {
        self.to = to;
        self
    }

    /// Whether the token names an Interest it is told for, one this session asked or the initial one of
    /// a link, whatever rows are to hear it: what a new link tells is news to all of them
    /// ([`Self::historical`]). Said as [`Self::heard`] is; unsaid, it names none.
    pub fn answering(&mut self, answers: bool) {
        self.answers = answers;
    }

    /// What [`Self::answering`] said: the token stood before this session heard of it.
    pub fn answers(&self) -> bool {
        self.answers
    }

    /// Whether the token answers a CURRENT interest, which only the rows that asked for history
    /// hear (`RemoteTokens::dispatch_declare_historical`).
    pub fn historical(&self) -> bool {
        self.historical
    }

    /// The key's place, for the token `token_id` that is no news and is handed out by its key and its
    /// id alone: one that answers a pending liveliness get. A record's token is one or the other, so a
    /// caller lends one place for both.
    #[cfg(feature = "liveliness-get")]
    pub fn key_room(&mut self, token_id: u64) -> &mut KeyexprRow {
        self.token_id = token_id;
        &mut self.key
    }

    /// Whether no other row of any token, a peer's or the session's own, said the token's key as the
    /// news was written, by the list the one block a session's key arena keeps a text in names of them
    /// (`crate::peer_tables::tokens_on`), so a caller need read none to know. `false` tells nothing:
    /// one told gone is on the list until its row goes, and a policy that keeps each row its own copy of
    /// the text has no list.
    pub fn said_alone(&self) -> bool {
        self.alone
    }

    /// The link of the face the token came over: the rows it reaches are those whose links admit
    /// it.
    pub fn face_link(&self) -> FaceLink {
        self.link
    }

    /// Hold the token `body` declares, which the rows of its peer refused, over the face of `link`:
    /// whether it names a key. It is no news, as its retraction names no row and its going cannot be
    /// told, so a caller tells it to nothing that counts the tokens present.
    #[cfg(feature = "codec-declare")]
    #[cold]
    pub fn hold_refused<PS: Storage, OS: Storage>(
        &mut self,
        body: &DeclareVariant<'_>,
        peer_keyexpr_table: MappingSpaces<'_, PS, OS>,
        historical: bool,
        link: FaceLink,
        composed: KeyexprOut<'_>,
    ) -> bool {
        let DeclareVariant::CodecZenohDeclToken(decl) = body else {
            return false;
        };
        match resolve_wireexpr_viewed(&decl.keyexpr.body, peer_keyexpr_table, composed) {
            Ok(Some(key)) => self.toward(super::remote::Audience::EVERY).write(
                LivelinessSampleKind::Put,
                key,
                None,
                decl.id,
                historical,
                link,
            ),
            _ => false,
        }
    }

    /// Hold the news of the token `token_id` on `keyexpr`, which came over the face of `link`:
    /// whether a row stands to hear it ([`Self::heard`]) and the key is held, which one past the row it
    /// is copied in is by `held` alone. `held` is the
    /// key of the session's key arena the token's row holds, or held until now, if it is of one.
    #[inline]
    fn write(
        &mut self,
        kind: LivelinessSampleKind,
        keyexpr: &str,
        held: Option<&crate::key_arena::KeyRef>,
        token_id: u64,
        historical: bool,
        link: FaceLink,
    ) -> bool {
        self.heard && self.hold(kind, keyexpr, held, token_id, historical, link)
    }

    /// [`Self::write`] of a token a row stands to hear.
    // Out of line: each reading of a token carried this copy past the question that skips it.
    #[inline(never)]
    fn hold(
        &mut self,
        kind: LivelinessSampleKind,
        keyexpr: &str,
        held: Option<&crate::key_arena::KeyRef>,
        token_id: u64,
        historical: bool,
        link: FaceLink,
    ) -> bool {
        self.key.clear();
        if self.key.push_str(keyexpr).is_err() && !self.hold_long(held) {
            return false;
        }
        self.kind = kind;
        self.token_id = token_id;
        self.historical = historical;
        self.link = link;
        // The row of a token that came is on the key's list; that of one that went is not.
        self.alone = held.is_some_and(|key| match kind {
            LivelinessSampleKind::Put => key.said_by_one(),
            LivelinessSampleKind::Delete => key.said_by_none(),
        });
        true
    }
}

/// Tell every row of `subs` a token on `keyexpr` from `from` reaches, through `cx`: how many.
/// `held` is the key of the session's key arena `keyexpr` is the whole text of, when it is one.
fn tell_reached<L: LocalLivelinessSubscribers, X>(
    subs: &mut L,
    cx: &mut X,
    kind: LivelinessSampleKind,
    keyexpr: &str,
    held: Option<&crate::key_arena::KeyRef>,
    token_id: u64,
    from: NewsFrom,
) -> usize
where
    L::Sink: LivelinessDelivered<X, L::RowId>,
{
    let face = from.face;
    let admits = move |links: RowLinks| links.admits(face);
    subs.fire_matching(keyexpr, from.historical, admits, |id, row| {
        L::Sink::tell_held(
            cx,
            id,
            row,
            LivelinessSample {
                kind,
                keyexpr,
                token_id,
            },
            held,
        )
    })
}

/// What a token's reading hands what it found to (`RemoteTokens::read_token_view`): whether
/// the token came or went, the key it is told under, the key of the session's key arena its row
/// keeps where the policy keeps one there, its id, and which of the rows it reaches are told; whether
/// the token was told. One told at once is told to every one of them: only a caller that takes the news
/// marks a token unsure.
#[cfg(all(feature = "codec-declare", feature = "storage-profile"))]
type TokenTold<'t> = dyn FnMut(
        LivelinessSampleKind,
        &str,
        Option<&crate::key_arena::KeyRef>,
        u64,
        super::remote::Audience,
    ) -> bool
    + 't;

/// What of a token's declaration no word of it says.
#[cfg(all(feature = "codec-declare", feature = "storage-profile"))]
#[derive(Clone, Copy)]
struct TokenWord {
    /// The last entity id handed out as it was read.
    given: crate::wire_id::EntityId,
    /// Whether the life before its node's may have said it ([`TokenNews::said_before`]).
    #[cfg(feature = "session-multicast")]
    former: bool,
}

#[cfg(all(feature = "codec-declare", feature = "storage-profile"))]
impl TokenWord {
    /// One of the life its node is in, read after `given`.
    const fn after(given: crate::wire_id::EntityId) -> Self {
        Self {
            given,
            #[cfg(feature = "session-multicast")]
            former: false,
        }
    }
}

/// Per-subscriber slot. Private to this module; consumers interact
/// through [`LivelinessSubscriberRegistry::register`] /
/// [`LivelinessSubscriberRegistry::unregister`] and the RAII handle
/// at the [`crate::session::LivelinessSubscriber`] layer.
struct LivelinessSubscriberSlot<C: LivelinessSampleSink, P: Storage = Profile> {
    /// R311gb (Track 2) — the slot's interest id (was the `HashMap` key;
    /// now carried in-row since the slot table is a linear `BoundedVec`).
    interest_id: u64,
    /// R311gb (Track 2) — the subscriber's keyexpr pattern, kept as the policy keeps a row's key
    /// ([`Storage::Key`]): inline in the row on the static policy, a block of the session's key
    /// arena on the lent one. Matching splits it on `/` at dispatch time into a stack chunk view.
    /// Empty literal chunks are preserved so `a//b` is distinguishable from `a/b`; the
    /// registry's `keyexpr` accessor returns this verbatim.
    pattern: P::Key,
    /// R311gb-3d — the delivery sink (DIP seam). Fired in registration
    /// order if multiple subscribers are declared on overlapping
    /// patterns. `C = BoxedLivelinessSampleSink` on AP, a consumer-
    /// supplied closed `enum` on MCU.
    sink: C,
    /// `true` when the subscriber requested CURRENT replay (the
    /// `history` flag on the outbound Interest sets the C bit).
    history: bool,
    /// `true` once the responder's `Declare(DeclFinal)` for this
    /// subscriber's `interest_id` has been observed inbound — i.e. the
    /// peer has finished replaying the historical token set. Stays
    /// `false` when `history == false` (no replay was requested; the flag
    /// is only meaningful for history-enabled subscribers).
    ///
    /// R311xx sets this from the `Declare(DeclFinal)` arm of
    /// [`Self::dispatch_messages`] (NOT an `Interest(Final)`, which the
    /// responder never sends — that was the pre-R311xx bug).
    history_complete: bool,
    /// The links the subscriber is told a peer's token through: zero-sized, and every link,
    /// without `link-sets`.
    links: RowLinks,
}

/// Application-layer registry tracking the LOCAL liveliness
/// subscribers wz has declared on this session, routing inbound
/// `Decl*Token` records to their keyexpr-matched callbacks. See
/// module-level docs for the dispatch contract and the
/// `peer_token_table` keyexpr-resolution mechanism.
///
/// S9a — the registry is the application's [`LivelinessSubscriberTable`] (the
/// subscriber slots) and one peer's declarations ([`RemoteDeclPeer`], whose tokens it reads
/// through [`RemoteTokens`]) together, the shape every AP session has always had. A process
/// serving several sessions holds the table once and a peer side per session, since a token id
/// is scoped to the session it came in on.
pub struct LivelinessSubscriberRegistry<C: LivelinessSampleSink, P: Storage = Profile> {
    table: LivelinessSubscriberTable<C, P>,
    peer: RemoteDeclPeer<P>,
    /// Where the peer's tokens keep their keys ([`Storage::Keys`]): the registry's one handle,
    /// lent to the tokens on every call that reaches their rows.
    keys: P::Keys,
}

/// The application's half of [`LivelinessSubscriberRegistry`]: the subscriber
/// slots and nothing a peer writes.
pub struct LivelinessSubscriberTable<C: LivelinessSampleSink, P: Storage = Profile> {
    /// R311gb (Track 2) — bounded slot table (was a `HashMap` keyed by
    /// `interest_id`; now a linear `BoundedVec` with the id carried
    /// in-row, scanned on register / unregister / accessor lookup —
    /// `caps::MAX_LIVELINESS_SUBSCRIPTIONS` is small so the linear scan is
    /// cheaper than a no-alloc map).
    slots: BoundedVec<LivelinessSubscriberSlot<C, P>, { caps::MAX_LIVELINESS_SUBSCRIPTIONS }, P>,
    /// The most liveliness subscribers the table admits (`MAX_LIVELINESS_SUBSCRIPTIONS`): what
    /// the creator of the table resolved ([`Self::limit_to`]), the build's value until it does.
    /// A growable table refuses nothing by its storage, so this is what bounds it; where the
    /// build fixes the bound to the storage's capacity it is held in no byte and the storage
    /// refuses alone.
    quota: crate::limits::MaxLivelinessSubscriptionsHeld,
    /// The longest pattern a slot holds (`MAX_KEYEXPR_BYTES`): what the creator of the table
    /// resolved ([`Self::limit_keys_to`]), the build's value until it does. Where the build fixes
    /// the bound to the slots' capacity it is held in no byte and the slots refuse alone.
    key_quota: crate::limits::MaxKeyexprBytesHeld,
    /// Where the slots keep their patterns ([`Storage::Keys`]): the session's key arena on the
    /// lent policy ([`Self::lent`]). A pattern with no room there is refused as a full table
    /// refuses the subscriber ([`RegisterError::TableFull`]).
    keys: P::Keys,
}

/// Whether a peer's retraction of a token the table does not hold is told under the key the
/// retraction carries, as zenoh's session tells it (`unheld-token-retraction`), or tells nothing, as
/// zenoh-pico's drops it.
#[cfg(all(feature = "codec-declare", feature = "storage-profile"))]
const TELLS_UNHELD_RETRACTION: bool = cfg!(feature = "unheld-token-retraction");

/// What its set lends of the tokens the peer declared, to read: each operation lent the set's key
/// handle.
impl<'v, P: Storage> crate::table_view::TableView<'v, RemoteTokens<P>> {
    /// Snapshot of how many peer-side `DeclToken` records are
    /// currently tracked. Equal to the number of `DeclToken` arrivals
    /// minus matching `UndeclToken` arrivals; bounded by the peer's
    /// declared token set. Test / diagnostic surface only.
    #[cfg(feature = "storage-profile")]
    pub fn count(self) -> usize {
        let (table, keys) = self.parts();
        table.count(keys)
    }

    /// How many `DeclToken`s this table refused: for a NEW id because it was
    /// full ([`caps::MAX_REMOTE_DECLS`]) or held the quota its creator stated
    /// (`limit_to`), or for a keyexpr longer than a row's text. Zero on
    /// the growable backing while no quota is stated, as its room refuses nothing.
    #[cfg(feature = "storage-profile")]
    pub fn refusals(self) -> u32 {
        let (table, keys) = self.parts();
        table.refusals(keys)
    }

    /// Whether the peer declared a token this table does not hold since its link came up
    /// (`RemoteTokens::misses`): what it lists ([`Self::iter`]) is then not all the peer holds.
    #[cfg(feature = "storage-profile")]
    pub fn misses(self) -> bool {
        let (table, _) = self.parts();
        table.misses()
    }

    /// The peer tokens this session currently knows, as `(decl id, keyexpr)`: the liveliness
    /// twin of `RemoteSubscriberRegistry::iter_declared`, and what the pure-Session admin host's
    /// `token/**` leg folds (§5.23). The insert runs before the callback fan and is not
    /// conditioned on a matching subscriber, mirroring `zenoh`'s
    /// `if let Entry::Vacant(e) = state.remote_tokens.entry(m.id)`, so a session with no
    /// liveliness subscriber still reports what its peer holds, as upstream's client hat does
    /// (`zenoh/src/net/routing/hat/client/token.rs` @ `fn sourced_tokens`).
    #[cfg(feature = "storage-profile")]
    pub fn iter(self) -> impl Iterator<Item = (u64, &'v str)> + 'v {
        let (table, keys) = self.parts();
        table.iter(keys)
    }

    /// Whether a token of the group's member tagged `sender` that was told gone with it waits for the
    /// member's word yet.
    #[cfg(all(
        feature = "session-multicast",
        feature = "codec-declare",
        feature = "storage-profile"
    ))]
    #[cold]
    pub fn holds_let_go(self, sender: u64) -> bool {
        let (table, keys) = self.parts();
        table.least_untold(keys, member_ids(sender)).is_some()
    }

    /// What the row of the token `id` on `key` says of it, where the peer holds one there.
    #[cfg(feature = "storage-profile")]
    pub fn said_on(self, id: u64, key: &str) -> Option<super::remote::RowSaid> {
        let (table, keys) = self.parts();
        let row = table.tokens(keys).find(id)?;
        (row.keyexpr.as_ref() == key).then_some(row.said)
    }

    /// Whether the peer holds the token `id`, on `key`, bound after no entity id past `given`, and
    /// did not take it back over another link (`take_back`).
    #[cfg(feature = "storage-profile")]
    pub fn holds(self, id: u64, key: &str, given: crate::wire_id::EntityId) -> bool {
        let (table, keys) = self.parts();
        table.holds(keys, id, key, given)
    }

    /// Whether a token the peer holds, and was not told gone with its member, is on a key that meets
    /// `keyexpr`: of a group's, one whose member, by its tag, `is_member` still, as those of one that
    /// went are let go of one at a time.
    #[cfg(feature = "storage-profile")]
    #[cold]
    pub fn stand_on(self, keyexpr: &str, is_member: &dyn Fn(u64) -> bool) -> bool {
        let (table, keys) = self.parts();
        table.tokens(keys).into_entries().any(|(id, row)| {
            !row.said.is_gone()
                && crate::wire_id::entity_member(id).is_none_or(is_member)
                && crate::keyexpr_match::keyexpr_intersects(row.keyexpr.as_ref(), keyexpr)
        })
    }

    /// Whether the peer was asked for all it declares and has not said the token `id` again since
    /// ([`crate::declare::remote::RowSaid::unheard`]): a test over this crate tells one state of a
    /// session from another by it.
    #[cfg(all(feature = "test-doors", feature = "storage-profile"))]
    pub fn unheard(self, id: u64) -> bool {
        let (table, keys) = self.parts();
        table
            .tokens(keys)
            .into_entries()
            .any(|(held, row)| held == id && row.said.unheard(TOKEN))
    }
}

/// A token the session knows, a peer's (`RemoteTokens::next_known_token`) or its own
/// ([`EntityKey::token`](crate::session_tables::EntityKey::token)), with all a reader asks of its row,
/// which it then finds once.
#[derive(Clone, Copy)]
pub struct KnownToken<'a> {
    /// The id its row holds it under.
    pub id: u64,
    /// Its key.
    pub key: &'a str,
    /// The key as the session's key arena keeps it, where the policy keeps its keys there: what a
    /// context that keeps a sample of the token may hold.
    held: Option<&'a crate::key_arena::KeyRef>,
}

impl<'a> KnownToken<'a> {
    /// The token a row holds under `id` on `key`.
    #[cfg(feature = "storage-profile")]
    pub(crate) fn of_row(id: u64, key: &'a impl crate::bounded::KeyBacking) -> Self {
        Self {
            id,
            key: key.as_str(),
            held: key.held(),
        }
    }

    /// Whether no other row of any token says its key ([`TokenNews::said_alone`]).
    #[cfg(feature = "storage-profile")]
    pub fn said_alone(&self) -> bool {
        self.held.is_some_and(crate::key_arena::KeyRef::said_by_one)
    }

    /// The rows of the tokens that say its key, its own among them, as
    /// [`tokens_on`](crate::peer_tables::tokens_on) reads them: from its row, so however many keys
    /// `keys` keeps none is looked for.
    ///
    /// # Safety
    /// As [`tokens_on`](crate::peer_tables::tokens_on)'s.
    #[cfg(wz_token_lists)]
    pub unsafe fn rows_on_key(
        &self,
        keys: &crate::key_arena::LentKeys,
    ) -> crate::peer_tables::TokenRows {
        // SAFETY: the caller's.
        unsafe {
            match self.held {
                Some(key) => crate::peer_tables::tokens_of(keys, key),
                None => crate::peer_tables::tokens_on(keys, self.key),
            }
        }
    }
}

/// What its set lends of the tokens the peer declared, to write: each operation lent the set's key
/// handle.
impl<'v, P: Storage> crate::table_view::TableViewMut<'v, RemoteTokens<P>> {
    /// The next token of a lost link, unbound, its `Delete` written into `news`: the one of the
    /// lowest id, as `flush_on_link_loss_while` retracts them, for a caller that hands it
    /// to the liveliness subscribers itself, one row at a time with the tables let go of. A link
    /// loss is a live event, so the news is not historical. `false` once none is left.
    #[cfg(feature = "storage-profile")]
    pub fn take_lost(&mut self, news: &mut TokenNews) -> bool {
        let (table, lent) = self.lent_parts();
        table.take_lost(lent, news)
    }

    /// The peer answered an ask for all it declares whole: the token of the lowest id it did not say
    /// again, unbound, its `Delete` written into `news` as [`Self::take_lost`] writes a lost link's.
    /// `false` once none is left, and the table holds every token of the peer's again. `after`: the id
    /// of the token this took last, past which the next is looked for first.
    #[cfg(all(feature = "codec-declare", feature = "storage-profile"))]
    #[cold]
    pub fn take_unheard(&mut self, news: &mut TokenNews, after: Option<u64>) -> bool {
        let (table, lent) = self.lent_parts();
        table.take_gone(lent, news, true, after)
    }

    /// Have the peer's token `id`, where the table holds it on `key` and it stands, taken back: the
    /// node it is of said so over another link, and the rows it reaches are told by the caller.
    /// Whether it stood. The row stays until this link's own word, or its end, lets go of it, and
    /// neither tells anything more.
    #[cfg(all(feature = "codec-declare", feature = "storage-profile"))]
    pub fn take_back(&mut self, id: u64, key: &str) -> bool {
        let (table, keys) = self.parts();
        let row = table.tokens(keys).find(id);
        let Some(said) = row
            .filter(|row| row.keyexpr.as_ref() == key)
            .map(|row| row.said)
        else {
            return false;
        };
        table
            .0
            .say(keys, TOKEN, id, super::remote::RowSaid::TAKEN_BACK);
        !said.is_gone()
    }

    /// The next token of the group's member tagged `sender` told gone as it is silent past its lease, or
    /// there again as it is heard in the life it said it in (`there`), its `Delete` or its `Put` written
    /// into `news`, and its row kept. `None` once none is left, and else its id and whether there is any
    /// news of it. `after` as [`Self::take_unheard`]'s.
    #[cfg(all(
        feature = "session-multicast",
        feature = "codec-declare",
        feature = "storage-profile"
    ))]
    #[cold]
    pub fn take_turned(
        &mut self,
        (sender, there): (u64, bool),
        news: &mut TokenNews,
        after: Option<u64>,
    ) -> Option<(u64, bool)> {
        let (table, lent) = self.lent_parts();
        let (keys, link) = lent.parts();
        let id = next_round(member_ids(sender), after, &|ids| {
            (table.0).least_row(keys, TOKEN, ids, &mut |said| {
                !said.taken_back() && said.untold(TOKEN) == there
            })
        })?;
        Some((id, table.turned(keys, id, there, link, news)))
    }

    /// Have the token `id`, on `key`, where it is told there and is not sure, be held by whoever was told
    /// `over`, another on that key that is over, too ([`super::remote::RowSaid::told_for`]).
    #[cfg(all(
        feature = "session-multicast",
        feature = "codec-declare",
        feature = "storage-profile"
    ))]
    #[cold]
    pub fn tell_for(&mut self, id: u64, key: &str, over: &TokenNews) {
        let (table, keys) = self.parts();
        let row = table.tokens(keys).find(id);
        let said = row
            .filter(|row| row.keyexpr.as_ref() == key)
            .map(|row| row.said);
        if let Some(said) = said.and_then(|said| said.told_for(over.to, over.given)) {
            table.0.say(keys, TOKEN, id, said);
        }
    }

    /// Free the id `id` of a token of a group's member for the one it declares by it now
    /// ([`DeclareCame::id_held`]), after `given`, the last entity id handed out: the token it named is
    /// held as one the member did not say again, and is let go of with those as its answer ends.
    #[cfg(all(feature = "codec-declare", feature = "storage-profile"))]
    pub fn set_aside(&mut self, id: u64, given: crate::wire_id::EntityId) {
        let (table, keys) = self.parts();
        table.0.set_aside(keys, TOKEN, id, given);
    }

    /// `dispatch_declare_view_historical` for a caller that hands the token to the
    /// liveliness subscribers itself, one row at a time with the tables let go of: the token is
    /// bound or unbound as there, and what the rows are to be told of it written into `news`.
    /// Whether there is any ([`DeclareCame::moved`]): none for a declaration of no token, a repeat,
    /// a refusal, which is said beside it, and a retraction that names no key.
    #[cfg(all(feature = "codec-declare", feature = "storage-profile"))]
    pub fn take_token_view<'a, PS: Storage, OS: Storage>(
        &mut self,
        body: &DeclareVariant<'_>,
        peer_keyexpr_table: impl Into<MappingSpaces<'a, PS, OS>>,
        historical: bool,
        composed: KeyexprOut<'_>,
        news: &mut TokenNews,
    ) -> DeclareCame {
        let (table, lent) = self.lent_parts();
        table.take_token_view(lent, body, peer_keyexpr_table, historical, composed, news)
    }

    /// Hold in `news` the key of the alive token `token` that `body` declares, which answers a pending
    /// get, where it is past the row a claim writes it in ([`TokenNews::key_room`]): whether it is
    /// held, which one that names no key and one the peer's keys have no room for are not.
    #[cfg(all(
        feature = "codec-declare",
        feature = "storage-profile",
        feature = "liveliness-get"
    ))]
    #[cold]
    #[inline(never)]
    pub fn hold_answer<'a, PS: Storage, OS: Storage>(
        &mut self,
        body: &DeclareVariant<'_>,
        peer_keyexpr_table: impl Into<MappingSpaces<'a, PS, OS>>,
        token: u64,
        news: &mut TokenNews,
    ) -> bool {
        let DeclareVariant::CodecZenohDeclToken(decl) = body else {
            return false;
        };
        let spaces = peer_keyexpr_table.into();
        let named = crate::wireexpr_resolve::ViewedParts::of(&decl.keyexpr.body).named(&spaces);
        let long = named.filter(|(base, rest)| {
            crate::caps::PEER_KEYS_RUN_LONGER
                && base.len().saturating_add(rest.len()) > KeyexprRow::CAPACITY
        });
        let (_, keys) = self.parts();
        let Some(long) = long.and_then(|(base, rest)| keys.joined(base, rest)) else {
            return false;
        };
        news.token_id = token;
        news.long.put(Some(long))
    }

    /// [`LivelinessSubscriberTable::dispatch_declare`], told whether the declaration is a
    /// HISTORICAL one — i.e. an answer to a CURRENT interest, which on the
    /// wire is a `Declare` carrying an outer `interest_id` other than a peer's initial
    /// interest (`crate::extbound::answers_current_interest`).
    ///
    /// A historical token is delivered ONLY to slots that asked for history.
    /// zenoh spells the rule `(!historical || sub.history)` at
    /// `zenoh/src/api/session.rs` @ `&& (!historical || sub.history)`, and
    /// derives the flag at its `DeclareToken` arm from the envelope, with the
    /// reason in its own comment: `zenoh/src/api/session.rs` @ `// interest_id is set if the Token is an Interest::Current.`
    ///
    /// WHY IT MATTERS, and why the flag cannot be dropped: `history = false`
    /// means "tell me about tokens that come alive FROM NOW ON". A second
    /// subscriber declaring with `history = true` pulls the peer's whole
    /// CURRENT set onto the same session, and without this gate every one of
    /// those pre-existing tokens is announced to the `history = false`
    /// subscriber as if it had just appeared — the exact event that subscriber
    /// declined. The tokens still enter `peer_token_table` either way (the gate
    /// is on DELIVERY, not on the table), which is upstream's split too: its
    /// `Entry::Vacant` insert runs before the callback fan.
    ///
    /// zenoh-pico has NO counterpart and cannot have one: its subscription
    /// record stores no `history` bit at all —
    /// `vendor/zenoh-pico/include/zenoh-pico/net/subscribe.h` @ `_z_subscriber_t`
    /// — the flag being consumed at register time and discarded, so pico fans a
    /// historical token to every matching subscription. wz follows zenoh here
    /// rather than pico: the two disagree, and this gate is the side that keeps
    /// `history = false` truthful.
    #[cfg(all(feature = "codec-declare", feature = "alloc"))]
    pub fn dispatch_declare_historical<
        'a,
        L: LocalLivelinessSubscribers,
        X,
        PS: Storage,
        OS: Storage,
    >(
        &mut self,
        subs: &mut L,
        cx: &mut X,
        body: &DeclareOwnedVariant,
        peer_keyexpr_table: impl Into<MappingSpaces<'a, PS, OS>>,
        historical: bool,
    ) where
        L::Sink: LivelinessDelivered<X, L::RowId>,
    {
        let (table, lent) = self.lent_parts();
        table.dispatch_declare_historical(lent, subs, cx, body, peer_keyexpr_table, historical)
    }
}

/// More of what its set lends of the tokens the peer declared, to write.
impl<'v, P: Storage> crate::table_view::TableViewMut<'v, RemoteTokens<P>> {
    /// Drop every token the peer declared, in place; the refusal counts are kept.
    #[cfg(feature = "storage-profile")]
    pub fn forget(&mut self) {
        let (table, keys) = self.parts();
        table.forget(keys)
    }
}

/// What its set lends of the tokens the peer declared to change that reaches no row.
impl<'v, P: Storage> crate::table_view::TableViewMut<'v, RemoteTokens<P>> {
    /// Hold the peer's table to the `MAX_REMOTE_DECLS` the creator of the session's tables
    /// resolved: a `DeclToken` for a NEW id that would leave more tokens than `quota` admits
    /// is refused and counted as a full table refuses it (`refusals`), and the tokens
    /// already held are kept, as a lowered soft limit keeps what it holds.
    #[cfg(feature = "storage-profile")]
    pub fn limit_to(&mut self, quota: crate::limits::MaxRemoteDeclsHeld) {
        self.parts().0.limit_to(quota)
    }

    /// Hold the peer's table to the `MAX_KEYEXPR_BYTES` the creator of the session's tables
    /// resolved: a `DeclToken` whose keyexpr is longer than `quota` admits is refused and
    /// counted (`refusals`), as one longer than a fixed row holds is, and the tokens
    /// already held are kept.
    #[cfg(feature = "storage-profile")]
    pub fn limit_keys_to(&mut self, quota: crate::limits::MaxKeyexprBytesHeld) {
        self.parts().0.limit_keys_to(quota)
    }
}

/// The tokens ONE peer has declared to this session, its declarations of the token kind
/// (`DeclKind::Token`): one row per token id, holding the keyexpr the `DeclToken` resolved to,
/// bound and unbound by the one body every kind of a peer's declarations shares, so the `Delete`
/// of an `UndeclToken`, which carries the id alone, names the keyexpr the `Put` did. zenoh-pico
/// keeps the same map of id to key per session (`vendor/zenoh-pico/src/session/liveliness.c` @
/// `_z_keyexpr_intmap_remove(&zn->_remote_tokens, id);`). What the token view adds over the rows is
/// the tokens' own rule: the first declaration of an id wins and a repeat tells nothing, and a
/// token declared by its keyexpr is held under an id of its own (`Self::bound_as`).
///
/// The rows are per SESSION, and the subscriber slots next to them are application-written: a
/// history replay is owed from the tokens THIS session's peer holds, so a replay run against
/// another session's rows would hand one peer's tokens to a subscriber of the other.
impl<P: Storage> RemoteTokens<P> {
    /// Snapshot of how many peer-side `DeclToken` records are
    /// currently tracked. Equal to the number of `DeclToken` arrivals
    /// minus matching `UndeclToken` arrivals; bounded by the peer's
    /// declared token set. Test / diagnostic surface only.
    #[cfg(feature = "storage-profile")]
    pub(crate) fn count(&self, keys: &P::Keys) -> usize {
        self.0.declared_count(keys, TOKEN)
    }

    /// Hold the peer's table to the `MAX_REMOTE_DECLS` the creator of the session's tables
    /// resolved: a `DeclToken` for a NEW id that would leave more tokens than `quota` admits
    /// is refused and counted as a full table refuses it (`refusals`), and the tokens
    /// already held are kept, as a lowered soft limit keeps what it holds.
    #[cfg(feature = "storage-profile")]
    pub fn limit_to(&mut self, quota: crate::limits::MaxRemoteDeclsHeld) {
        self.0.limit_to(TOKEN, quota);
    }

    /// Hold the peer's table to the `MAX_KEYEXPR_BYTES` the creator of the session's tables
    /// resolved: a `DeclToken` whose keyexpr is longer than `quota` admits is refused and
    /// counted (`refusals`), as one longer than a fixed row holds is, and the tokens
    /// already held are kept.
    #[cfg(feature = "storage-profile")]
    pub fn limit_keys_to(&mut self, quota: crate::limits::MaxKeyexprBytesHeld) {
        self.0.limit_keys_to(TOKEN, quota);
    }

    /// The quota the peer's token keyexprs are held to (`MAX_KEYEXPR_BYTES`): what the creator
    /// of the session's tables stated ([`Self::limit_keys_to`]), the build's value until it did.
    #[cfg(feature = "storage-profile")]
    pub fn key_quota(&self) -> crate::limits::MaxKeyexprBytesHeld {
        self.0.key_quota(TOKEN)
    }

    /// The quota the peer's table is held to (`MAX_REMOTE_DECLS`): what the creator of the
    /// session's tables stated ([`Self::limit_to`]), the build's value until it did.
    #[cfg(feature = "storage-profile")]
    pub fn quota(&self) -> crate::limits::MaxRemoteDeclsHeld {
        self.0.quota(TOKEN)
    }

    /// How many `DeclToken`s this table refused: for a NEW id because it was
    /// full ([`caps::MAX_REMOTE_DECLS`]) or held the quota its creator stated
    /// ([`Self::limit_to`]), or for a keyexpr longer than a row's text. Zero on
    /// the growable backing while no quota is stated, as its room refuses nothing.
    #[cfg(feature = "storage-profile")]
    pub(crate) fn refusals(&self, keys: &P::Keys) -> u32 {
        self.0.refusals(keys, TOKEN)
    }

    /// Whether the peer declared a token this table does not hold since its link came up: one
    /// refused, or one whose key did not resolve. The tokens it lists are then not all the peer
    /// holds, until the link is lost.
    #[cfg(feature = "storage-profile")]
    pub(crate) fn misses(&self) -> bool {
        self.0.misses(TOKEN)
    }

    /// The peer tokens this session currently knows, as `(decl id, keyexpr)`: the liveliness
    /// twin of `RemoteSubscriberRegistry::iter_declared`, and what the pure-Session admin host's
    /// `token/**` leg folds (§5.23). The insert runs before the callback fan and is not
    /// conditioned on a matching subscriber, mirroring `zenoh`'s
    /// `if let Entry::Vacant(e) = state.remote_tokens.entry(m.id)`, so a session with no
    /// liveliness subscriber still reports what its peer holds, as upstream's client hat does
    /// (`zenoh/src/net/routing/hat/client/token.rs` @ `fn sourced_tokens`).
    #[cfg(feature = "storage-profile")]
    pub(crate) fn iter<'a>(
        &'a self,
        keys: &'a P::Keys,
    ) -> impl Iterator<Item = (u64, &'a str)> + 'a {
        self.0.iter_declared(keys, TOKEN)
    }

    /// Drop every token the peer declared, in place; the refusal counts are kept.
    #[cfg(feature = "storage-profile")]
    pub(crate) fn forget(&mut self, keys: &P::Keys) {
        self.0.forget(keys, TOKEN);
    }
}

/// The peer's token rows: the remote declarations of the token kind, the one place they are
/// reached.
#[cfg(feature = "storage-profile")]
impl<P: Storage> RemoteTokens<P> {
    /// The rows, to read.
    fn tokens<'a>(&'a self, keys: &'a P::Keys) -> super::remote::DeclaredRows<'a, P> {
        self.0.rows(keys, TOKEN)
    }

    /// Whether the token `id` is held on `key`, bound after no entity id past `given`, and not taken
    /// back over another link of its node.
    fn holds(&self, keys: &P::Keys, id: u64, key: &str, given: crate::wire_id::EntityId) -> bool {
        self.tokens(keys)
            .find(id)
            .is_some_and(|row| row.said.stands(given) && row.keyexpr.as_ref() == key)
    }

    /// The least of `ids` a token told gone with its member is held under.
    #[cfg(all(
        feature = "session-multicast",
        feature = "codec-declare",
        feature = "storage-profile"
    ))]
    fn least_untold(&self, keys: &P::Keys, ids: core::ops::RangeInclusive<u64>) -> Option<u64> {
        let mut untold = |said: super::remote::RowSaid| said.untold(TOKEN);
        self.0.least_row(keys, TOKEN, ids, &mut untold)
    }

    /// Tell the token `id` gone, or there again (`there`), its row kept, by `news`: whether there is any,
    /// as none is of one told so before.
    #[cfg(all(
        feature = "session-multicast",
        feature = "codec-declare",
        feature = "storage-profile"
    ))]
    fn turned(
        &mut self,
        keys: &P::Keys,
        id: u64,
        there: bool,
        link: FaceLink,
        news: &mut TokenNews,
    ) -> bool {
        let given = news.given;
        self.turn(keys, id, there, given, &mut |kind, key, held, id, to| {
            (news.toward(to)).write(kind, key, held, id, false, link)
        })
    }

    /// The same, after `given`, the last entity id handed out, by `told`, whose answer this is.
    #[cfg(all(
        feature = "session-multicast",
        feature = "codec-declare",
        feature = "storage-profile"
    ))]
    fn turn(
        &mut self,
        keys: &P::Keys,
        id: u64,
        there: bool,
        given: crate::wire_id::EntityId,
        told: &mut TokenTold<'_>,
    ) -> bool {
        let said = self.tokens(keys).find(id).map(|row| row.said);
        let Some((now, to)) = said.and_then(|said| said.told(given, there)) else {
            return false;
        };
        let kind = if there {
            LivelinessSampleKind::Put
        } else {
            LivelinessSampleKind::Delete
        };
        self.says(keys, id, (now, kind, Some(to)), told)
    }

    /// Have the row of the token `id` say `now` and hand `told` the token's `kind` for those it is news
    /// to, where there are any: `told`'s answer, and `false` where none are.
    // Out of line: a silence, a return and a token said again all tell a row that stays by it.
    #[cfg(all(
        feature = "session-multicast",
        feature = "codec-declare",
        feature = "storage-profile"
    ))]
    #[cold]
    #[inline(never)]
    fn says(
        &mut self,
        keys: &P::Keys,
        id: u64,
        (now, kind, to): (
            super::remote::RowSaid,
            LivelinessSampleKind,
            Option<super::remote::Audience>,
        ),
        told: &mut TokenTold<'_>,
    ) -> bool {
        self.0.say(keys, TOKEN, id, now);
        let row = to.zip(self.tokens(keys).find(id));
        row.is_some_and(|(to, row)| {
            let held = crate::bounded::KeyBacking::held(&row.keyexpr);
            told(kind, row.keyexpr.as_ref(), held, id, to)
        })
    }
}

/// The least id of `ids` that `least` answers past `after`, the one answered last, or, where none is
/// past it, of those up to it: the next of a walk that lets go of the tables between two steps, while
/// a row it passed may come to be one it is to take. It passes each row once, and once more for the
/// end of the walk.
#[cfg(feature = "storage-profile")]
fn next_round(
    ids: core::ops::RangeInclusive<u64>,
    after: Option<u64>,
    least: &dyn Fn(core::ops::RangeInclusive<u64>) -> Option<u64>,
) -> Option<u64> {
    let Some(after) = after.filter(|after| ids.contains(after)) else {
        return least(ids);
    };
    let past = after.checked_add(1).filter(|past| past <= ids.end());
    past.and_then(|past| least(past..=*ids.end()))
        .or_else(|| least(*ids.start()..=after))
}

/// Tell the log of a token said again on another key than its id is held on.
#[cfg(all(feature = "codec-declare", feature = "storage-profile"))]
#[cold]
#[inline(never)]
fn tell_other_key() {
    crate::diag_warn!("a peer said a liveliness token again on another key: the first is kept");
}

/// More of what its set lends of the tokens the peer declared, to write.
impl<'v, P: Storage> crate::table_view::TableViewMut<'v, RemoteTokens<P>> {
    /// Give the rows lent through the set's handle back through it: what the owner of the keys does
    /// before the keys change or the table goes, as the table cannot reach its rows without them.
    #[cfg(feature = "storage-profile")]
    pub fn release(&mut self) {
        let (table, keys) = self.parts();
        table.release(keys)
    }
}

impl<P: Storage> RemoteTokens<P> {
    /// Give the rows lent through `keys` back through them: what the owner of the keys does
    /// before the keys change or the table goes, as the table cannot reach its rows without them.
    #[cfg(feature = "storage-profile")]
    pub(crate) fn release(&mut self, keys: &P::Keys) {
        self.0.release(keys, TOKEN);
    }
}

impl<C: LivelinessSampleSink, P: Storage> Default for LivelinessSubscriberRegistry<C, P> {
    fn default() -> Self {
        Self {
            table: LivelinessSubscriberTable::default(),
            peer: RemoteDeclPeer::default(),
            keys: Default::default(),
        }
    }
}

/// The tokens' rows lent through the registry's keys go back through them.
#[cfg(feature = "storage-profile")]
impl<C: LivelinessSampleSink, P: Storage> Drop for LivelinessSubscriberRegistry<C, P> {
    fn drop(&mut self) {
        self.peer.release_all(&self.keys);
    }
}

impl<C: LivelinessSampleSink, P: Storage> Default for LivelinessSubscriberTable<C, P> {
    fn default() -> Self {
        Self {
            slots: BoundedVec::default(),
            quota: Default::default(),
            key_quota: Default::default(),
            keys: Default::default(),
        }
    }
}

impl<C: LivelinessSampleSink, P: Storage> core::ops::Deref for LivelinessSubscriberRegistry<C, P> {
    type Target = LivelinessSubscriberTable<C, P>;

    fn deref(&self) -> &LivelinessSubscriberTable<C, P> {
        &self.table
    }
}

impl<C: LivelinessSampleSink, P: Storage> core::ops::DerefMut
    for LivelinessSubscriberRegistry<C, P>
{
    fn deref_mut(&mut self) -> &mut LivelinessSubscriberTable<C, P> {
        &mut self.table
    }
}

impl<C: LivelinessSampleSink> LivelinessSubscriberRegistry<C, Profile> {
    /// New empty registry over an explicit sink backing `C`, of this build's storage
    /// profile. No slots, empty peer-token table.
    ///
    /// R311gb-3d — the generic constructor (no-`alloc` / MCU entry point,
    /// paired with [`register`](Self::register) taking an explicit sink).
    /// AP callers use the inferring `new`
    /// shorthand, which fixes `C = BoxedLivelinessSampleSink`. Defined for the
    /// profile alone, so it names its storage policy by itself.
    pub fn with_sink_backing() -> Self {
        Self::default()
    }
}

impl<C: LivelinessSampleSink, P: Storage> LivelinessSubscriberRegistry<C, P> {
    /// The peer's side of this registry, for a caller that wants its table or its
    /// counters by name.
    pub fn peer(&self) -> crate::table_view::TableView<'_, RemoteTokens<P>> {
        crate::table_view::TableView::new(self.peer.kind(), &self.keys)
    }

    /// [`RemoteTokens::limit_to`] for this registry's peer.
    #[cfg(feature = "storage-profile")]
    pub fn limit_peer_to(&mut self, quota: crate::limits::MaxRemoteDeclsHeld) {
        self.peer.limit_to(TOKEN, quota);
    }

    /// [`RemoteTokens::limit_keys_to`] for this registry's peer.
    #[cfg(feature = "storage-profile")]
    pub fn limit_peer_keys_to(&mut self, quota: crate::limits::MaxKeyexprBytesHeld) {
        self.peer.limit_keys_to(TOKEN, quota);
    }

    /// [`LivelinessSubscriberTable::register`] against this registry's peer.
    pub fn register(
        &mut self,
        interest_id: u64,
        keyexpr: &str,
        history: bool,
        sink: C,
    ) -> Result<bool, RegisterError>
    where
        P: SeqsGrow,
    {
        self.table.register(
            crate::table_view::TableView::new(self.peer.kind(), &self.keys),
            interest_id,
            keyexpr,
            history,
            sink,
        )
    }

    /// Snapshot of how many peer-side `DeclToken` records are currently tracked;
    /// see `RemoteTokens::count`.
    #[cfg(feature = "storage-profile")]
    pub fn peer_token_count(&self) -> usize {
        self.peer().count()
    }

    /// How many `DeclToken`s this registry refused; see `RemoteTokens::refusals`.
    #[cfg(feature = "storage-profile")]
    pub fn peer_token_refusals(&self) -> u32 {
        self.peer().refusals()
    }

    /// The peer tokens this session currently knows; see `RemoteTokens::iter`.
    #[cfg(feature = "storage-profile")]
    pub fn iter_peer_tokens(&self) -> impl Iterator<Item = (u64, &str)> + '_ {
        self.peer().iter()
    }

    /// [`LivelinessSubscriberTable::dispatch_declare`] for this registry's peer.
    #[cfg(all(feature = "codec-declare", feature = "alloc"))]
    pub fn dispatch_declare<'a, PS: Storage, OS: Storage>(
        &mut self,
        body: &DeclareOwnedVariant,
        peer_keyexpr_table: impl Into<MappingSpaces<'a, PS, OS>>,
    ) {
        self.table.dispatch_declare(
            crate::table_view::TableViewMut::new(self.peer.kind_mut(), &self.keys),
            body,
            peer_keyexpr_table,
        );
    }

    /// [`LivelinessSubscriberTable::dispatch_declare_historical`] for this
    /// registry's peer.
    #[cfg(all(feature = "codec-declare", feature = "alloc"))]
    pub fn dispatch_declare_historical<'a, PS: Storage, OS: Storage>(
        &mut self,
        body: &DeclareOwnedVariant,
        peer_keyexpr_table: impl Into<MappingSpaces<'a, PS, OS>>,
        historical: bool,
    ) {
        self.table.dispatch_declare_historical(
            crate::table_view::TableViewMut::new(self.peer.kind_mut(), &self.keys),
            body,
            peer_keyexpr_table,
            historical,
        );
    }

    /// [`LivelinessSubscriberTable::flush_peer_tokens_on_link_loss`] for this
    /// registry's peer.
    pub fn flush_peer_tokens_on_link_loss(&mut self) -> usize {
        self.table
            .flush_peer_tokens_on_link_loss(crate::table_view::TableViewMut::new(
                self.peer.kind_mut(),
                &self.keys,
            ))
    }

    /// [`LivelinessSubscriberTable::replay_known_tokens`] for this registry's peer.
    pub fn replay_known_tokens(&mut self, interest_id: u64) -> usize {
        self.table.replay_known_tokens(
            crate::table_view::TableView::new(self.peer.kind(), &self.keys),
            interest_id,
        )
    }

    /// [`LivelinessSubscriberTable::register_unreplayed`].
    pub fn register_unreplayed(
        &mut self,
        interest_id: u64,
        keyexpr: &str,
        history: bool,
        sink: C,
    ) -> Result<bool, RegisterError>
    where
        P: SeqsGrow,
    {
        self.table
            .register_unreplayed(interest_id, keyexpr, history, sink)
    }

    /// [`LivelinessSubscriberTable::next_known_token`] for this registry's peer.
    pub fn next_known_token(&self, interest_id: u64, after: Option<u64>) -> Option<KnownToken<'_>> {
        self.table.next_known_token(
            crate::table_view::TableView::new(self.peer.kind(), &self.keys),
            interest_id,
            after,
        )
    }

    /// [`LivelinessSubscriberTable::dispatch_messages`] for this registry's peer.
    #[cfg(feature = "alloc")]
    pub fn dispatch_messages<'a, PS: Storage, OS: Storage>(
        &mut self,
        messages: &[NetworkMessage],
        peer_keyexpr_table: impl Into<MappingSpaces<'a, PS, OS>>,
    ) {
        self.table.dispatch_messages(
            crate::table_view::TableViewMut::new(self.peer.kind_mut(), &self.keys),
            messages,
            peer_keyexpr_table,
        );
    }

    /// [`LivelinessSubscriberTable::dispatch_messages_unclaimed`] for this
    /// registry's peer.
    #[cfg(feature = "alloc")]
    pub fn dispatch_messages_unclaimed<'a, PS: Storage, OS: Storage>(
        &mut self,
        messages: &[NetworkMessage],
        peer_keyexpr_table: impl Into<MappingSpaces<'a, PS, OS>>,
        claimed: &dyn Fn(u64) -> bool,
    ) {
        self.table.dispatch_messages_unclaimed(
            crate::table_view::TableViewMut::new(self.peer.kind_mut(), &self.keys),
            messages,
            peer_keyexpr_table,
            claimed,
        );
    }

    /// One record lent where its frame lies, by its kind: a Declare told to this registry's
    /// liveliness subscribers through its peer's tokens (`RemoteTokens::dispatch_record_unclaimed`),
    /// with no get claiming any.
    #[cfg(all(feature = "storage-profile", feature = "codec-declare"))]
    pub fn dispatch_record<'a, PS: Storage, OS: Storage>(
        &mut self,
        record: &crate::driver_loop::InPlaceRecord<'_, '_>,
        peer_keyexpr_table: impl Into<MappingSpaces<'a, PS, OS>>,
    ) {
        crate::table_view::TableViewMut::new(self.peer.kind_mut(), &self.keys)
            .dispatch_record_unclaimed(
                &mut self.table,
                &mut (),
                record,
                peer_keyexpr_table,
                &|_| false,
            );
    }
}

impl<C: LivelinessSampleSink> LivelinessSubscriberTable<C, Profile> {
    /// New empty table over an explicit sink backing `C`, of this build's storage
    /// profile. No slots.
    pub fn with_sink_backing() -> Self {
        Self::default()
    }
}

impl<C: LivelinessSampleSink, P: Storage> LivelinessSubscriberTable<C, P> {
    /// Hold the table to the `MAX_LIVELINESS_SUBSCRIPTIONS` its creator resolved: a registration
    /// that would leave more subscribers than `quota` admits is refused
    /// ([`RegisterError::TableFull`]), and the subscribers already in are kept, as a lowered soft
    /// limit keeps what it holds.
    pub fn limit_to(&mut self, quota: crate::limits::MaxLivelinessSubscriptionsHeld) {
        self.quota = quota;
    }

    /// Hold the table to the `MAX_KEYEXPR_BYTES` its creator resolved: a subscriber whose
    /// pattern is longer than `quota` admits is refused ([`RegisterError::KeyexprTooLong`]), as
    /// a fixed slot that cannot hold it refuses it, and the subscribers already in are kept.
    pub fn limit_keys_to(&mut self, quota: crate::limits::MaxKeyexprBytesHeld) {
        self.key_quota = quota;
    }

    /// Register a subscriber slot keyed by `interest_id`. Returns
    /// `false` if `interest_id` is already registered — callers
    /// allocate fresh ids through
    /// `crate::session_glue::SessionLinkActions::alloc_next_interest_id`
    /// so collision is a programming error, not a runtime condition.
    ///
    /// `keyexpr` is the subscriber's pattern (zenoh-pico semantics:
    /// `*` matches one chunk, `**` matches zero or more chunks);
    /// every matching inbound `DeclToken` / `UndeclToken` fires the
    /// callback with the resolved keyexpr literal. `history = true`
    /// records the subscriber's request for CURRENT replay (the C
    /// bit on the outbound Interest); the flag is consumed by
    /// [`Self::history_complete`] queries and by the R311xx
    /// `Declare(DeclFinal)` arm of `Self::dispatch_messages`.
    ///
    /// R311gb-3d — takes an explicit [`LivelinessSampleSink`] (the DIP
    /// seam; `C = BoxedLivelinessSampleSink` on AP, a consumer-supplied
    /// closed `enum` on MCU). The `Session::declare_liveliness_subscriber`
    /// surface keeps its `impl FnMut(LivelinessSample)` closure shape and
    /// wraps it in a `BoxedLivelinessSampleSink` before calling here.
    ///
    /// R311gb (Track 2) — takes the keyexpr by `&str` (stored as the slot's key,
    /// [`Storage::Key`]) and is fallible on the no-alloc backing:
    /// `Ok(true)` = newly registered, `Ok(false)` = duplicate
    /// `interest_id` (no-op), `Err(TableFull)` = slot table at capacity,
    /// `Err(KeyexprTooLong)` = keyexpr exceeds [`caps::MAX_KEYEXPR_BYTES`].
    /// On every backing a registration past the quota the creator stated
    /// ([`Self::limit_to`]) is `Err(TableFull)`, and a keyexpr past the key bound
    /// it stated ([`Self::limit_keys_to`]) is `Err(KeyexprTooLong)`.
    ///
    /// S9a — `peer` is the registering session's peer side: a history subscriber
    /// is replayed the tokens THAT peer holds.
    pub fn register<Q: Storage>(
        &mut self,
        peer: crate::table_view::TableView<'_, RemoteTokens<Q>>,
        interest_id: u64,
        keyexpr: &str,
        history: bool,
        sink: C,
    ) -> Result<bool, RegisterError>
    where
        P: SeqsGrow,
    {
        let (peer, keys) = peer.parts();
        if !self.insert_slot(interest_id, keyexpr, history, RowLinks::ANY, sink)? {
            return Ok(false);
        }
        // R311y790 — a history subscriber is owed the tokens THIS session
        // already knows before the peer's CURRENT reply adds any. Both
        // upstreams do the replay inside their register function
        // (zenoh-pico `_z_register_liveliness_subscriber` calls
        // `_z_liveliness_subscription_trigger_history` between the register
        // and the Interest emit, `vendor/zenoh-pico/src/net/liveliness.c`
        // @ `_z_liveliness_subscription_trigger_history(_Z_RC_IN_VAL(zn)`; zenoh runs
        // it before `send_interest`, `zenoh/src/api/session.rs`
        // @ `let known_tokens = if history {`), and so
        // does this — folding it in is what makes both wz declare paths
        // (literal and aliased) correct with one rule instead of two
        // call-site copies that can drift.
        if history {
            self.replay_known_tokens(crate::table_view::TableView::new(peer, keys), interest_id);
        }
        Ok(true)
    }

    /// [`Self::register`] with no replay: a subscriber with `history` is marked so, and is handed
    /// the tokens this session already knows by its caller, one at a time
    /// ([`Self::next_known_token`]), as an engine that calls its callbacks with no lock held
    /// hands them.
    pub fn register_unreplayed(
        &mut self,
        interest_id: u64,
        keyexpr: &str,
        history: bool,
        sink: C,
    ) -> Result<bool, RegisterError>
    where
        P: SeqsGrow,
    {
        self.insert_slot(interest_id, keyexpr, history, RowLinks::ANY, sink)
    }

    /// [`Self::register_unreplayed`] of a subscriber told a peer's token only through the links
    /// `links` admits: what a table several faces share keeps for a subscriber restricted to some
    /// links.
    pub fn register_unreplayed_linked(
        &mut self,
        interest_id: u64,
        keyexpr: &str,
        history: bool,
        links: RowLinks,
        sink: C,
    ) -> Result<bool, RegisterError>
    where
        P: SeqsGrow,
    {
        self.insert_slot(interest_id, keyexpr, history, links, sink)
    }

    /// Hold a slot for subscriber `interest_id` on `keyexpr`: `false` for an id held already.
    fn insert_slot(
        &mut self,
        interest_id: u64,
        keyexpr: &str,
        history: bool,
        links: RowLinks,
        sink: C,
    ) -> Result<bool, RegisterError>
    where
        P: SeqsGrow,
    {
        // Duplicate check by linear scan (the slot table is a `BoundedVec`
        // now, not a keyed map). Fresh ids come from
        // `alloc_next_interest_id`, so a collision is a programming error.
        if self.slots.iter().any(|s| s.interest_id == interest_id) {
            return Ok(false);
        }
        if !self
            .quota
            .admits_in::<P>(self.slots.len().saturating_add(1))
        {
            return Err(RegisterError::TableFull);
        }
        if !self.key_quota.admits_in::<P>(keyexpr.len()) {
            return Err(RegisterError::KeyexprTooLong);
        }
        let pattern = self.keys.key(keyexpr).map_err(|unkept| match unkept {
            KeyUnkept::TooLong => RegisterError::KeyexprTooLong,
            KeyUnkept::NoRoom => RegisterError::TableFull,
        })?;
        self.slots
            .push(LivelinessSubscriberSlot {
                interest_id,
                pattern,
                sink,
                history,
                history_complete: false,
                links,
            })
            .map_err(|_| RegisterError::TableFull)?;
        Ok(true)
    }

    /// Remove a subscriber slot. Returns `true` when a slot was
    /// removed, `false` when no slot matched (idempotent on a
    /// double-unregister). The RAII handle's `Drop` calls this; an
    /// explicit `LivelinessSubscriber::undeclare` ahead of the drop
    /// covers the same call site.
    pub fn unregister(&mut self, interest_id: u64) -> bool {
        let before = self.slots.len();
        self.slots.retain(|s| s.interest_id != interest_id);
        before != self.slots.len()
    }

    /// Mark the subscriber with `interest_id` as history-complete.
    /// Called from the R311xx `Declare(DeclFinal)` inbound arm. No-op
    /// when the id is unknown (the peer may emit a `DeclFinal` for an
    /// id whose subscriber was already unregistered locally; dropping
    /// the signal silently is the correct response).
    pub fn mark_history_complete(&mut self, interest_id: u64) {
        if let Some(slot) = self.slots.iter_mut().find(|s| s.interest_id == interest_id) {
            slot.history_complete = true;
        }
    }

    /// Number of currently-registered subscriber slots. Useful for
    /// diagnostic surfaces and unit tests.
    pub fn slot_count(&self) -> usize {
        self.slots.len()
    }

    /// Borrow the keyexpr string a subscriber was declared on.
    /// Returns `None` for an unknown `interest_id`. Carried for
    /// debug logging — the matching engine uses `pattern_chunks`,
    /// not this view.
    pub fn keyexpr(&self, interest_id: u64) -> Option<&str> {
        self.slots
            .iter()
            .find(|s| s.interest_id == interest_id)
            .map(|slot| &*slot.pattern)
    }

    /// `true` when the subscriber requested CURRENT replay AND the
    /// peer has signaled history-complete via its `Declare(DeclFinal)`.
    /// Returns `false` for an unknown id, for a `history = false`
    /// subscriber (no replay requested → flag never flips), or
    /// before the peer's `Declare(DeclFinal)` arrives.
    pub fn history_complete(&self, interest_id: u64) -> bool {
        self.slots
            .iter()
            .find(|s| s.interest_id == interest_id)
            .map(|slot| slot.history && slot.history_complete)
            .unwrap_or(false)
    }

    /// R311gb (Track 2) — no-heap fire entry: fan a borrowed liveliness
    /// sample `(kind, keyexpr, token_id)` to every slot whose pattern
    /// matches `keyexpr`, delivering the `LivelinessSample` view to each
    /// matching sink. Borrow-driven (the caller supplies the resolved
    /// keyexpr), so it is the MCU no-heap fan-out; the `alloc` wire path
    /// (`dispatch_declare`) resolves the keyexpr
    /// through the peer table + `peer_token_table` and funnels through
    /// the same fan. Returns the count of slots fired.
    pub fn dispatch_sample_borrowed(
        &mut self,
        kind: LivelinessSampleKind,
        keyexpr: &str,
        token_id: u64,
    ) -> usize {
        // The BORROWED fan is the live plane by construction: it carries no
        // envelope, so there is no `interest_id` that could make it a CURRENT
        // answer. `false` is the derived value here, not a default.
        tell_reached(
            self,
            &mut (),
            kind,
            keyexpr,
            None,
            token_id,
            NewsFrom::LIVE_UNNAMED,
        )
    }

    /// Route an inbound `Declare` envelope's inner body through the
    /// matching subscriber slots. Updates `peer_token_table` on
    /// `DeclToken` arrival (so a later `UndeclToken` can resolve back
    /// to the same keyexpr) and removes the entry on `UndeclToken`
    /// arrival.
    ///
    /// `peer_keyexpr_table` is the shared mapping table populated by
    /// [`crate::pubsub::SubscriberRegistry`] from inbound
    /// `Declare(DeclKexpr)` records. A `DeclToken` whose keyexpr
    /// references an undeclared peer mapping silently drops (mirror
    /// of `crate::declare::liveliness::LivelinessRegistry::dispatch_declare`'s
    /// "no resolved keyexpr → no fire" contract — recording the slot
    /// match without the resolved keyexpr would surface a half-truth
    /// to the callback).
    ///
    /// R311gb (Track 2) — `all(codec-declare, alloc)`-gated: consumes the
    /// owned `DeclareOwnedVariant` (codec) + the `alloc` `peer_token_table`
    /// resolution, then funnels through the no-heap
    /// [`dispatch_sample_borrowed`](Self::dispatch_sample_borrowed) SSOT.
    ///
    /// An UNSOLICITED declaration — the live plane. A declaration that
    /// ANSWERS a CURRENT interest is historical and belongs to
    /// [`dispatch_declare_historical`](Self::dispatch_declare_historical);
    /// the two share one body, the way `dispatch_messages` shares
    /// [`dispatch_messages_unclaimed`](Self::dispatch_messages_unclaimed)'s.
    #[cfg(all(feature = "codec-declare", feature = "alloc"))]
    pub fn dispatch_declare<'a, Q: Storage, PS: Storage, OS: Storage>(
        &mut self,
        peer: crate::table_view::TableViewMut<'_, RemoteTokens<Q>>,
        body: &DeclareOwnedVariant,
        peer_keyexpr_table: impl Into<MappingSpaces<'a, PS, OS>>,
    ) {
        let (peer, lent) = peer.into_lent();
        peer.dispatch_declare_historical(lent, self, &mut (), body, peer_keyexpr_table, false);
    }

    /// `RemoteTokens::dispatch_declare_historical` with the slots' own sinks.
    #[cfg(all(feature = "codec-declare", feature = "alloc"))]
    pub fn dispatch_declare_historical<'a, Q: Storage, PS: Storage, OS: Storage>(
        &mut self,
        peer: crate::table_view::TableViewMut<'_, RemoteTokens<Q>>,
        body: &DeclareOwnedVariant,
        peer_keyexpr_table: impl Into<MappingSpaces<'a, PS, OS>>,
        historical: bool,
    ) {
        let (peer, lent) = peer.into_lent();
        peer.dispatch_declare_historical(lent, self, &mut (), body, peer_keyexpr_table, historical);
    }

    /// `RemoteTokens::dispatch_declare_view_historical` with the slots' own sinks.
    #[cfg(all(feature = "codec-declare", feature = "storage-profile"))]
    pub fn dispatch_declare_view_historical<'a, 'f, Q: Storage, PS: Storage, OS: Storage>(
        &mut self,
        peer: crate::table_view::TableViewMut<'_, RemoteTokens<Q>>,
        body: &DeclareVariant<'f>,
        peer_keyexpr_table: impl Into<MappingSpaces<'a, PS, OS>>,
        historical: bool,
    ) {
        let (peer, lent) = peer.into_lent();
        peer.dispatch_declare_view_historical(
            lent,
            self,
            &mut (),
            body,
            peer_keyexpr_table,
            historical,
        );
    }

    /// R311y521 — flush EVERY remote token, firing a `Delete` to each matching
    /// subscriber slot. Returns how many tokens were flushed.
    ///
    /// This is the link-loss path, and it is a direct transcription of
    /// zenoh-pico's `_z_liveliness_subscription_undeclare_all`
    /// (`src/session/liveliness.c:99-120`), which pico calls from
    /// `_zp_unicast_failed_result` (`src/transport/unicast/lease.c:74-78`) the
    /// moment a unicast transport fails.
    ///
    /// Without it a remote token outlives the link that announced it: the peer
    /// is gone, no `UndeclToken` will ever arrive for it (the link that would
    /// have carried it is what died), and every liveliness subscriber goes on
    /// believing the token is alive. wz's `reset_for_reopen` rebuilds link and
    /// handshake state and touches no registry, so before this the stale entry
    /// also survived the RE-open — and a re-declared token then fired a second
    /// `Put` for something the application was never told had gone.
    ///
    /// The table is DRAINED BEFORE any sink runs, mirroring pico's own move
    /// ("it is safe to just move the data" — `liveliness.c:103-106`): a sink
    /// that re-declares during the fan-out then lands in the fresh table
    /// instead of an entry being iterated. Here the drain is also what makes
    /// the `&mut self` fan-out borrow legal, so the two reasons agree.
    ///
    /// Delete order is by token id, which is a TEST-determinism choice and not
    /// a wire property — pico's intmap order is its own, and no correct
    /// consumer may depend on either.
    /// R311y536 — the BODY is `alloc`-gated, not the function, and the
    /// asymmetry is the defect this closes. `peer_token_table` is itself
    /// `#[cfg(feature = "storage-profile")]` (it is the wire-side resolution state; the
    /// no-alloc control plane takes the keyexpr directly through
    /// `dispatch_sample_borrowed`), and this method reached that field, plus
    /// `alloc::vec::Vec` and `String`, with no gate at all. So every no-alloc
    /// build of this crate failed with four errors — E0433 on `alloc`, E0425
    /// on `String`, and E0609 twice on the absent field — which is why the
    /// hosted `no_std` cross-compile (Layer G) and the `wz-runtime-coop` arm of
    /// Layer C1l were both red while every host lane stayed green.
    ///
    /// Gating the BODY rather than the function keeps the signature stable
    /// (`feedback_signature_stability`), mirroring the sole caller
    /// `Observer::flush_liveliness_on_link_loss`, which has the identical
    /// shape one level up: a body-level cfg with a `0` fallback. `0` is the
    /// honest answer without `alloc` — there is no peer-token table, so
    /// nothing was flushed.
    ///
    /// S9a — drained one token at a time, lowest id first, each taken out of the
    /// table before its `Delete` fires: the order and the "no entry is being
    /// iterated while a sink runs" property are the ones a drain-then-sort gave,
    /// and nothing is collected, so a link loss allocates nothing on the fixed
    /// backing. `peer` is the session whose link was lost.
    pub fn flush_peer_tokens_on_link_loss<Q: Storage>(
        &mut self,
        peer: crate::table_view::TableViewMut<'_, RemoteTokens<Q>>,
    ) -> usize {
        self.flush_peer_tokens_on_link_loss_while(peer, &mut || true)
            .0
    }

    /// `RemoteTokens::flush_on_link_loss_while` with the slots' own sinks.
    pub fn flush_peer_tokens_on_link_loss_while<Q: Storage>(
        &mut self,
        peer: crate::table_view::TableViewMut<'_, RemoteTokens<Q>>,
        room: &mut dyn FnMut() -> bool,
    ) -> (usize, bool) {
        let (peer, lent) = peer.into_lent();
        peer.flush_on_link_loss_while(lent, self, &mut (), room)
    }

    /// `RemoteTokens::replay_known_tokens` with the slots' own sinks.
    pub fn replay_known_tokens<Q: Storage>(
        &mut self,
        peer: crate::table_view::TableView<'_, RemoteTokens<Q>>,
        interest_id: u64,
    ) -> usize {
        peer.table()
            .replay_known_tokens(peer.lent(), self, &mut (), interest_id)
    }

    /// `RemoteTokens::next_known_token` for subscriber `interest_id` of these slots.
    pub fn next_known_token<'p, Q: Storage>(
        &self,
        peer: crate::table_view::TableView<'p, RemoteTokens<Q>>,
        interest_id: u64,
        after: Option<u64>,
    ) -> Option<KnownToken<'p>> {
        let (peer, keys) = peer.parts();
        peer.next_known_token(
            keys,
            &AskedKey::new(self.pattern_of(interest_id)?),
            crate::wire_id::EntityId::MAX,
            after,
        )
    }

    /// Drain a `&[NetworkMessage]` through `Self::dispatch_declare`
    /// (the `Decl*Token` sample fan) and flip
    /// [`Self::mark_history_complete`] on the responder's
    /// `Declare(DeclFinal)` terminator — the message that ENDS a CURRENT
    /// replay, carrying our `interest_id` (pico
    /// `_z_interest_process_declare_final`,
    /// `vendor/zenoh-pico/src/session/interest.c:508`; mirror of the
    /// liveliness-GET registry's `fire_final_for`). An inbound `Interest`
    /// is the responder's concern (`LocalTokenRegistry`), not the
    /// subscriber's — pico's `_z_interest_process_interest_final`
    /// (interest.c:524) is a TODO no-op — so `Interest` messages are
    /// ignored here. (R311xx: the prior R281 wire-up flipped
    /// history-complete on an `Interest(Final)` the responder never
    /// sends, so the snapshot-complete signal never fired on a real
    /// wz<->wz / wz<->pico exchange.)
    #[cfg(feature = "alloc")]
    pub fn dispatch_messages<'a, Q: Storage, PS: Storage, OS: Storage>(
        &mut self,
        peer: crate::table_view::TableViewMut<'_, RemoteTokens<Q>>,
        messages: &[NetworkMessage],
        peer_keyexpr_table: impl Into<MappingSpaces<'a, PS, OS>>,
    ) {
        self.dispatch_messages_unclaimed(peer, messages, peer_keyexpr_table, &|_| false);
    }

    /// `RemoteTokens::dispatch_messages_unclaimed` with the slots' own sinks.
    #[cfg(feature = "alloc")]
    pub fn dispatch_messages_unclaimed<'a, Q: Storage, PS: Storage, OS: Storage>(
        &mut self,
        peer: crate::table_view::TableViewMut<'_, RemoteTokens<Q>>,
        messages: &[NetworkMessage],
        peer_keyexpr_table: impl Into<MappingSpaces<'a, PS, OS>>,
        claimed: &dyn Fn(u64) -> bool,
    ) {
        let (peer, lent) = peer.into_lent();
        peer.dispatch_messages_unclaimed(
            lent,
            self,
            &mut (),
            messages,
            peer_keyexpr_table,
            claimed,
        );
    }
}

/// The slots are found by their Interest's id, which is the row's id here.
impl<C: LivelinessSampleSink, P: Storage> LocalLivelinessSubscribers
    for LivelinessSubscriberTable<C, P>
{
    type Sink = C;
    type RowId = u64;

    fn fire_matching<A, D>(
        &mut self,
        keyexpr: &str,
        historical: bool,
        mut admits: A,
        mut deliver: D,
    ) -> usize
    where
        A: FnMut(RowLinks) -> bool,
        D: FnMut(u64, RowAccess<'_, C>),
    {
        let mut fired: usize = 0;
        for slot in self.slots.iter_mut() {
            // R2359 — a HISTORICAL delivery (an answer to a CURRENT interest)
            // reaches only the slots that asked for history. zenoh's own
            // predicate is `zenoh/src/api/session.rs` @ `&& (!historical || sub.history)`,
            // evaluated per subscriber in exactly this position: after the
            // origin test and before the keyexpr match, on the SAME slot list
            // the live fan walks.
            if historical && !slot.history {
                continue;
            }
            // R2662 (open-debt item 763) — INTERSECTION: `keyexpr` is a TOKEN
            // keyexpr and nothing forbids it carrying a wildcard. On the fixed
            // backing a pattern or a keyexpr deeper than
            // `MAX_KEYEXPR_CHUNKS` chunks fires nothing rather than being
            // matched truncated; the matcher applies that bound itself.
            if keyexpr_intersects(&slot.pattern, keyexpr) && admits(slot.links) {
                deliver(slot.interest_id, RowAccess::Held(&mut slot.sink));
                fired = fired.saturating_add(1);
            }
        }
        fired
    }

    fn pattern_of(&self, interest_id: u64) -> Option<&str> {
        self.keyexpr(interest_id)
    }

    fn links_of(&self, interest_id: u64) -> RowLinks {
        self.slots
            .iter()
            .find(|slot| slot.interest_id == interest_id)
            .map_or(RowLinks::ANY, |slot| slot.links)
    }

    fn row_of(&mut self, interest_id: u64) -> Option<(u64, RowAccess<'_, C>)> {
        self.slots
            .iter_mut()
            .find(|slot| slot.interest_id == interest_id)
            .map(|slot| (interest_id, RowAccess::Held(&mut slot.sink)))
    }

    fn mark_history_complete(&mut self, interest_id: u64) {
        LivelinessSubscriberTable::mark_history_complete(self, interest_id);
    }
}

/// More of what its set lends of the tokens the peer declared, to read.
impl<'v, P: Storage> crate::table_view::TableView<'v, RemoteTokens<P>> {
    /// R311y790 — replay the peer tokens this session ALREADY knows to the one
    /// subscriber `interest_id` names, as `Put` samples. Returns how many were
    /// replayed. Called by [`register`](LivelinessSubscriberTable::register) for a `history = true`
    /// slot; both upstreams do exactly this at declare time — zenoh collects
    /// `state.remote_tokens` intersecting the new subscriber's keyexpr and
    /// calls its callback with an empty-payload `Put`
    /// (`zenoh/src/api/session.rs`
    /// @ `let known_tokens = if history {`), and zenoh-pico's
    /// `_z_liveliness_subscription_trigger_history` walks `zn->_remote_tokens`
    /// and does the same (`vendor/zenoh-pico/src/net/liveliness.c`
    /// @ `z_result_t _z_liveliness_subscription_trigger_history(`).
    ///
    /// The peer's CURRENT reply is NOT a substitute for this, which is why it
    /// is not merely a latency optimisation: a zenoh router suppresses
    /// re-declaring a token it has already declared to that face
    /// (`net/routing/hat/router/token.rs:127`), so a SECOND history subscriber
    /// on one wz session received an EMPTY history where both upstreams give
    /// it the full set — silently, since the responder still terminates the
    /// replay with its `Declare(DeclFinal)` and `history_complete` flips true.
    ///
    /// ONLY the named slot fires; this is deliberately not
    /// `tell` (a code span, not a link: that helper is
    /// private and a doc link to it is a broken one). The replay is
    /// owed to the subscriber that just declared — every other matching slot
    /// was already told about these tokens when they arrived live, and firing
    /// them again would report the same token appearing twice to an
    /// application that counts presence.
    ///
    /// The replay cannot double-fire against the peer's own CURRENT reply
    /// either: an inbound `DeclToken` for an id already in `peer_token_table`
    /// is dropped by the R311y769 first-declaration-wins guard in
    /// `dispatch_declare` (a code span, not a link: that method is gated on
    /// `all(codec-declare, alloc)` and the link breaks in builds without it).
    ///
    /// Replay order is by token id. That is a TEST-determinism choice and not
    /// a wire property — the same call the sibling
    /// [`flush_peer_tokens_on_link_loss`](LivelinessSubscriberTable::flush_peer_tokens_on_link_loss)
    /// records, and neither upstream's map order is defined.
    ///
    /// The BODY is `alloc`-gated, not the function (signature stability, the
    /// same shape as the sibling flush): `peer_token_table` is the wire-side
    /// resolution state and does not exist on the no-alloc control plane, so
    /// `0` is the honest answer there — nothing is known to replay.
    pub fn replay_known_tokens<L: LocalLivelinessSubscribers, X>(
        self,
        subs: &mut L,
        cx: &mut X,
        interest_id: u64,
    ) -> usize
    where
        L::Sink: LivelinessDelivered<X, L::RowId>,
    {
        self.table()
            .replay_known_tokens(self.lent(), subs, cx, interest_id)
    }

    /// The token of this peer a walk of what the session knows on `pattern` reads next, a
    /// subscriber's history or a snapshot's answer: the one of the lowest id above `after` (any,
    /// for `None`) whose keyexpr intersects it and which was bound after no entity id past
    /// `given`: a token bound since the subscriber of the id after it was declared is that
    /// subscriber's news, and a walk of every token gives `EntityId::MAX`. `None` once there is
    /// none, and on a backing with no peer token table. The scan is over at most
    /// `caps::MAX_REMOTE_DECLS` rows.
    pub fn next_known_token(
        self,
        pattern: &AskedKey<'_>,
        given: crate::wire_id::EntityId,
        after: Option<u64>,
    ) -> Option<KnownToken<'v>> {
        let (table, keys) = self.parts();
        table.next_known_token(keys, pattern, given, after)
    }

    /// The token this peer declared under `id`, where its row is on `key`.
    #[cfg(feature = "storage-profile")]
    pub fn known_token(self, id: u64, key: &str) -> Option<KnownToken<'v>> {
        let (table, keys) = self.parts();
        let row = table.tokens(keys).find(id)?;
        let token = KnownToken::of_row(id, &row.keyexpr);
        (token.key == key).then_some(token)
    }
}

/// More of what its set lends of the tokens the peer declared, to write.
impl<'v, P: Storage> crate::table_view::TableViewMut<'v, RemoteTokens<P>> {
    /// `LivelinessSubscriberTable::dispatch_declare_historical` for a `Declare` the in-place receive
    /// path lends ([`IterationEvent::InPlace`](crate::driver_loop::IterationEvent::InPlace)): the same two arms over the
    /// declaration as it is decoded where its frame lies. Only the reading differs
    /// (the keyexpr by [`resolve_wireexpr_viewed`], the retraction's extension chain by
    /// [`crate::declare_ext_keyexpr::resolve_ext_keyexpr_in`], each the rule the
    /// owned form's resolver shares); the reading is `Self::read_token_view`, the one a caller
    /// that takes each token's news reads through too (`Self::take_token_view`).
    #[cfg(all(feature = "codec-declare", feature = "storage-profile"))]
    pub fn dispatch_declare_view_historical<
        'a,
        'f,
        L: LocalLivelinessSubscribers,
        X,
        PS: Storage,
        OS: Storage,
    >(
        &mut self,
        subs: &mut L,
        cx: &mut X,
        body: &DeclareVariant<'f>,
        peer_keyexpr_table: impl Into<MappingSpaces<'a, PS, OS>>,
        historical: bool,
    ) where
        L::Sink: LivelinessDelivered<X, L::RowId>,
    {
        let (table, lent) = self.lent_parts();
        table.dispatch_declare_view_historical(lent, subs, cx, body, peer_keyexpr_table, historical)
    }

    /// `Self::take_token_view` for a declaration the copying receive decoded.
    #[cfg(all(
        feature = "codec-declare",
        feature = "storage-profile",
        feature = "alloc"
    ))]
    pub fn take_token<'a, PS: Storage, OS: Storage>(
        &mut self,
        body: &DeclareOwnedVariant,
        peer_keyexpr_table: impl Into<MappingSpaces<'a, PS, OS>>,
        historical: bool,
        news: &mut TokenNews,
    ) -> bool {
        let (table, lent) = self.lent_parts();
        table.take_token(lent, body, peer_keyexpr_table, historical, news)
    }

    /// [`LivelinessSubscriberTable::flush_peer_tokens_on_link_loss`] for a caller whose subscribers take a bounded
    /// number of samples at a time: before each token `room` says whether its `Delete` can be
    /// taken now, and the tokens left when it says no stay here for a later call, in the
    /// same order. How many were flushed, and whether none is left.
    pub fn flush_on_link_loss_while<L: LocalLivelinessSubscribers, X>(
        &mut self,
        subs: &mut L,
        cx: &mut X,
        room: &mut dyn FnMut() -> bool,
    ) -> (usize, bool)
    where
        L::Sink: LivelinessDelivered<X, L::RowId>,
    {
        let (table, lent) = self.lent_parts();
        table.flush_on_link_loss_while(lent, subs, cx, room)
    }

    /// [`LivelinessSubscriberTable::dispatch_messages`], skipping any `Declare` whose outer
    /// `interest_id` a caller CLAIMS.
    ///
    /// A liveliness GET's replies are interest_id-tagged and match this
    /// registry's keyexpr patterns just as an unsolicited declaration does, so
    /// without this filter a snapshot fires every matching subscription: the
    /// application is told a token "came alive" at the instant of its own
    /// unrelated query, and the token enters the peer table as if it had been
    /// announced. zenoh routes such a declare to the query and `return`s
    /// before both (`zenoh/src/api/session.rs`
    /// @ `query.callback.call(reply);`).
    ///
    /// THE CLAIM IS PER-ID, NOT PER-SOLICITATION, and that distinction is the
    /// whole of the rule: a HISTORY subscriber's own CURRENT replay is
    /// interest_id-tagged too, and it must arrive. Only an id a pending GET
    /// still owns is skipped.
    ///
    /// The two entry points share ONE body: `dispatch_messages` is this with a
    /// closure that claims nothing.
    #[cfg(feature = "alloc")]
    pub fn dispatch_messages_unclaimed<
        'a,
        L: LocalLivelinessSubscribers,
        X,
        PS: Storage,
        OS: Storage,
    >(
        &mut self,
        subs: &mut L,
        cx: &mut X,
        messages: &[NetworkMessage],
        peer_keyexpr_table: impl Into<MappingSpaces<'a, PS, OS>>,
        claimed: &dyn Fn(u64) -> bool,
    ) where
        L::Sink: LivelinessDelivered<X, L::RowId>,
    {
        let (table, lent) = self.lent_parts();
        table.dispatch_messages_unclaimed(lent, subs, cx, messages, peer_keyexpr_table, claimed)
    }

    #[inline(never)]
    #[cfg(all(feature = "storage-profile", feature = "codec-declare"))]
    pub fn dispatch_record_unclaimed<
        'a,
        L: LocalLivelinessSubscribers,
        X,
        PS: Storage,
        OS: Storage,
    >(
        &mut self,
        subs: &mut L,
        cx: &mut X,
        record: &crate::driver_loop::InPlaceRecord<'_, '_>,
        peer_keyexpr_table: impl Into<MappingSpaces<'a, PS, OS>>,
        claimed: &dyn Fn(u64) -> bool,
    ) where
        L::Sink: LivelinessDelivered<X, L::RowId>,
    {
        let (table, lent) = self.lent_parts();
        table.dispatch_record_unclaimed(lent, subs, cx, record, peer_keyexpr_table, claimed)
    }
}

/// The token fan of ONE peer: what that peer's `Decl*Token` records, its link's loss and a
/// history subscriber's replay do to the session's liveliness subscribers `subs`, each matched
/// row told through `cx` ([`LivelinessDelivered`]). The subscribers are the application's, one
/// table for every session; the tokens are this peer's.
impl<P: Storage> RemoteTokens<P> {
    /// [`LivelinessSubscriberTable::dispatch_declare`], told whether the declaration is a
    /// HISTORICAL one — i.e. an answer to a CURRENT interest, which on the
    /// wire is a `Declare` carrying an outer `interest_id` other than a peer's initial
    /// interest (`crate::extbound::answers_current_interest`).
    ///
    /// A historical token is delivered ONLY to slots that asked for history.
    /// zenoh spells the rule `(!historical || sub.history)` at
    /// `zenoh/src/api/session.rs` @ `&& (!historical || sub.history)`, and
    /// derives the flag at its `DeclareToken` arm from the envelope, with the
    /// reason in its own comment: `zenoh/src/api/session.rs` @ `// interest_id is set if the Token is an Interest::Current.`
    ///
    /// WHY IT MATTERS, and why the flag cannot be dropped: `history = false`
    /// means "tell me about tokens that come alive FROM NOW ON". A second
    /// subscriber declaring with `history = true` pulls the peer's whole
    /// CURRENT set onto the same session, and without this gate every one of
    /// those pre-existing tokens is announced to the `history = false`
    /// subscriber as if it had just appeared — the exact event that subscriber
    /// declined. The tokens still enter `peer_token_table` either way (the gate
    /// is on DELIVERY, not on the table), which is upstream's split too: its
    /// `Entry::Vacant` insert runs before the callback fan.
    ///
    /// zenoh-pico has NO counterpart and cannot have one: its subscription
    /// record stores no `history` bit at all —
    /// `vendor/zenoh-pico/include/zenoh-pico/net/subscribe.h` @ `_z_subscriber_t`
    /// — the flag being consumed at register time and discarded, so pico fans a
    /// historical token to every matching subscription. wz follows zenoh here
    /// rather than pico: the two disagree, and this gate is the side that keeps
    /// `history = false` truthful.
    #[cfg(all(feature = "codec-declare", feature = "alloc"))]
    pub(crate) fn dispatch_declare_historical<
        'a,
        L: LocalLivelinessSubscribers,
        X,
        PS: Storage,
        OS: Storage,
    >(
        &mut self,
        lent: crate::table_view::SetLent<'_, P::Keys>,
        subs: &mut L,
        cx: &mut X,
        body: &DeclareOwnedVariant,
        peer_keyexpr_table: impl Into<MappingSpaces<'a, PS, OS>>,
        historical: bool,
    ) where
        L::Sink: LivelinessDelivered<X, L::RowId>,
    {
        let peer_keyexpr_table = peer_keyexpr_table.into();
        let (keys, face) = lent.parts();
        let from = NewsFrom { historical, face };
        self.read_token(
            keys,
            body,
            peer_keyexpr_table,
            TokenWord::after(BEFORE_EVERY_ROW),
            &mut |kind, key, held, id, _| tell_reached(subs, cx, kind, key, held, id, from) > 0,
        );
    }

    /// `LivelinessSubscriberTable::dispatch_declare_historical` for a `Declare` the in-place receive
    /// path lends ([`IterationEvent::InPlace`](crate::driver_loop::IterationEvent::InPlace)): the same two arms over the
    /// declaration as it is decoded where its frame lies. Only the reading differs
    /// (the keyexpr by [`resolve_wireexpr_viewed`], the retraction's extension chain by
    /// [`crate::declare_ext_keyexpr::resolve_ext_keyexpr_in`], each the rule the
    /// owned form's resolver shares); the reading is `Self::read_token_view`, the one a caller
    /// that takes each token's news reads through too (`Self::take_token_view`).
    #[cfg(all(feature = "codec-declare", feature = "storage-profile"))]
    pub(crate) fn dispatch_declare_view_historical<
        'a,
        'f,
        L: LocalLivelinessSubscribers,
        X,
        PS: Storage,
        OS: Storage,
    >(
        &mut self,
        lent: crate::table_view::SetLent<'_, P::Keys>,
        subs: &mut L,
        cx: &mut X,
        body: &DeclareVariant<'f>,
        peer_keyexpr_table: impl Into<MappingSpaces<'a, PS, OS>>,
        historical: bool,
    ) where
        L::Sink: LivelinessDelivered<X, L::RowId>,
    {
        let (keys, face) = lent.parts();
        let from = NewsFrom { historical, face };
        // Composed in the frame on every profile: a token read where it lies takes no heap.
        let mut composed = KeyexprRow::new_static();
        self.read_token_view(
            keys,
            body,
            peer_keyexpr_table.into(),
            TokenWord::after(BEFORE_EVERY_ROW),
            (&mut composed).into(),
            &mut |kind, key, held, id, _| tell_reached(subs, cx, kind, key, held, id, from) > 0,
        );
    }

    /// The token rule a token's bind (`RemoteDeclPeer::bind`, which keeps the row of an id held)
    /// is asked under: the id a token a peer declared under `id` on `resolved` is held under,
    /// or what its declaration came to: refused for one past the last id one can be held under, counted,
    /// which the rows then miss.
    #[cfg(all(feature = "codec-declare", feature = "storage-profile"))]
    fn bound_as(&mut self, keys: &P::Keys, id: u64, resolved: &str) -> Result<u64, DeclareCame> {
        // A token declared by its keyexpr (id `0`) is not one id repeated but a token for each
        // keyexpr: it is held under an id of its own, found again by the keyexpr. Without
        // `sourced-tokens` it is held under `0`, as zenoh-pico keeps a token by the id it came by, and
        // one of a group's member under that member's.
        #[cfg(not(feature = "sourced-tokens"))]
        let _ = (keys, resolved);
        #[cfg(feature = "sourced-tokens")]
        let id = if super::remote::names_none(id) {
            match self.0.sourced_id(keys, TOKEN, id, resolved) {
                Ok(held) => held,
                // No id left past the ones held: refused and counted as a full table refuses, and
                // not held under an id another token has.
                Err(None) => {
                    self.0.count_refused(keys, TOKEN);
                    self.0.miss(TOKEN);
                    return Err(DeclareCame::REFUSED);
                }
                Err(Some(next)) => next,
            }
        } else {
            id
        };
        Ok(id)
    }

    /// The id a peer's retraction of `id` names and the row it unbinds, whichever form carried it
    /// (`named` is the key its extension names, `peer_keyexpr_table` the spaces it resolves in): the
    /// row's own text, taken out of the table, with what the row said, or `None` for an id the table
    /// never held.
    #[cfg(all(feature = "codec-declare", feature = "storage-profile"))]
    fn unbind_undeclared<'k, PS: Storage, OS: Storage>(
        &mut self,
        keys: &P::Keys,
        id: u64,
        named: Option<ExtKeyexpr<'k>>,
        peer_keyexpr_table: MappingSpaces<'k, PS, OS>,
        composed: KeyexprOut<'k>,
    ) -> (
        u64,
        Option<(crate::id_map::KeyText<P>, super::remote::RowSaid)>,
    ) {
        // A retraction by keyexpr (id `0`) names a token held under the id its declaration was
        // given: the one the keyexpr was found under.
        let id = peer_keyexpr_table.sourced(TOKEN, id);
        #[cfg(feature = "sourced-tokens")]
        let id = if super::remote::names_none(id) {
            match crate::declare_ext_keyexpr::resolve_ext_keyexpr_in(
                named,
                peer_keyexpr_table,
                composed,
            ) {
                Ok(Some(text)) => self.0.sourced_id(keys, TOKEN, id, text).unwrap_or(id),
                _ => id,
            }
        } else {
            id
        };
        // Read only to find a token declared by its keyexpr, which a build without
        // `sourced-tokens` holds under the id it came by.
        #[cfg(not(feature = "sourced-tokens"))]
        let _ = (named, peer_keyexpr_table, composed);
        let row = self.0.unbind(keys, TOKEN, id);
        (id, row.map(|row| (row.keyexpr, row.said)))
    }

    /// The keyexpr a retraction is told under: the text `removed`, the row it unbound, held, or,
    /// for an id the table never held, the one the retraction carries (`named` against
    /// `peer_keyexpr_table`), composed in `composed`, where the build tells such a retraction
    /// (`unheld-token-retraction`). `None` when it carries none either, or the build tells none.
    /// `KeyText` is a `String` on the growable backing and a bounded buffer on the fixed one, so
    /// both are read as a `&str` and neither allocates here.
    #[cfg(all(feature = "codec-declare", feature = "storage-profile"))]
    fn retracted_key<'r, PS: Storage, OS: Storage>(
        removed: Option<&'r crate::id_map::KeyText<P>>,
        named: Option<ExtKeyexpr<'r>>,
        peer_keyexpr_table: MappingSpaces<'r, PS, OS>,
        composed: KeyexprOut<'r>,
    ) -> Option<&'r str> {
        match removed {
            Some(s) => Some(s.as_ref()),
            // Without `unheld-token-retraction`, as zenoh-pico's session drops a retraction of an
            // id it does not hold (`vendor/zenoh-pico/src/session/liveliness.c` @
            // `z_result_t _z_liveliness_process_remote_token_undeclare(_z_session_t *zn, uint32_t id,`).
            None if !TELLS_UNHELD_RETRACTION => None,
            // R311y769 — the id is unknown, so FALL BACK to the keyexpr
            // the retraction carries itself. zenoh reaches its
            // `else if m.ext_wire_expr.wire_expr != WireExpr::empty()`
            // branch here (`api/session.rs:2679-2708`) and delivers the
            // Delete all the same.
            //
            // This is what a SOURCED retraction always looks like: zenoh
            // identifies a sourced token by its KEYEXPR, not an id (the
            // id is 0, as a relay's retraction writes it), so the table can never
            // hold it and dropping on a table miss
            // discarded every one of them.
            //
            // [`resolve_ext_keyexpr`](crate::declare_ext_keyexpr::resolve_ext_keyexpr)
            // rather than the literal-only `read_ext_keyexpr`, because
            // the ext may name an alias, in the space the ext's own mapping
            // bit names. An ext that is absent or names
            // an alias the peer never declared resolves to `None`, and
            // then nothing fires — a Delete for a keyexpr nobody named
            // would be worse than the drop this replaces.
            //
            // S9a — [`resolve_ext_keyexpr_in`](crate::declare_ext_keyexpr::resolve_ext_keyexpr_in):
            // the same rule composed in a bounded buffer, because this arm
            // is what a PEER reaches with an id the table never held, and a
            // peer must not be able to make the registry build a `String`.
            None => crate::declare_ext_keyexpr::resolve_ext_keyexpr_in(
                named,
                peer_keyexpr_table,
                composed,
            )
            .ok()
            .flatten(),
        }
    }

    /// [`Self::dispatch_declare_view_historical`] for a caller that hands the token to the
    /// liveliness subscribers itself, one row at a time with the tables let go of: the token is
    /// bound or unbound as there, and what the rows are to be told of it written into `news`.
    /// Whether there is any ([`DeclareCame::moved`]): none for a declaration of no token, a repeat,
    /// a refusal, which is said beside it, and a retraction that names no key.
    #[cfg(all(feature = "codec-declare", feature = "storage-profile"))]
    pub(crate) fn take_token_view<'a, PS: Storage, OS: Storage>(
        &mut self,
        lent: crate::table_view::SetLent<'_, P::Keys>,
        body: &DeclareVariant<'_>,
        peer_keyexpr_table: impl Into<MappingSpaces<'a, PS, OS>>,
        historical: bool,
        composed: KeyexprOut<'_>,
        news: &mut TokenNews,
    ) -> DeclareCame {
        let (keys, link) = lent.parts();
        self.read_token_view(
            keys,
            body,
            peer_keyexpr_table.into(),
            news.word(),
            composed,
            &mut |kind, key, held, id, to| {
                (news.toward(to)).write(kind, key, held, id, historical, link)
            },
        )
    }

    /// `Self::take_token_view` for a declaration the copying receive decoded.
    #[cfg(all(
        feature = "codec-declare",
        feature = "storage-profile",
        feature = "alloc"
    ))]
    pub(crate) fn take_token<'a, PS: Storage, OS: Storage>(
        &mut self,
        lent: crate::table_view::SetLent<'_, P::Keys>,
        body: &DeclareOwnedVariant,
        peer_keyexpr_table: impl Into<MappingSpaces<'a, PS, OS>>,
        historical: bool,
        news: &mut TokenNews,
    ) -> bool {
        let (keys, link) = lent.parts();
        self.read_token(
            keys,
            body,
            peer_keyexpr_table.into(),
            news.word(),
            &mut |kind, key, held, id, to| {
                (news.toward(to)).write(kind, key, held, id, historical, link)
            },
        )
    }

    /// The one reading of a token's declaration or retraction lent where its frame lies: the
    /// token bound or unbound, and what its key's holders and the rows are told of it handed to
    /// `told` (`Self::told_declared`, `Self::told_undeclared`), whose answer it returns as what the
    /// Declare came to, beside whether the rows refused the token; nothing for a declaration of no
    /// token. The subscribers told at once and the news a caller hands
    /// out later are both read here. A key the declaration's frame does not hold whole is composed
    /// in `composed`, the caller's.
    // Written into each caller: a build hands its tokens out by the fan or by the news, so it holds
    // one body, whose `told` is then no call through a table.
    #[cfg(all(feature = "codec-declare", feature = "storage-profile"))]
    #[inline(always)]
    fn read_token_view<PS: Storage, OS: Storage>(
        &mut self,
        keys: &P::Keys,
        body: &DeclareVariant<'_>,
        peer_keyexpr_table: MappingSpaces<'_, PS, OS>,
        word: TokenWord,
        composed: KeyexprOut<'_>,
        told: &mut TokenTold<'_>,
    ) -> DeclareCame {
        match body {
            DeclareVariant::CodecZenohDeclToken(decl) => {
                let id = peer_keyexpr_table.sourced(TOKEN, decl.id);
                let declared = peer_keyexpr_table.declared_keys();
                let resolved =
                    resolve_wireexpr_viewed(&decl.keyexpr.body, peer_keyexpr_table, composed);
                if crate::caps::PEER_KEYS_RUN_LONGER && resolved.is_err() {
                    let named = crate::wireexpr_resolve::ViewedParts::of(&decl.keyexpr.body);
                    let named = named.named(&peer_keyexpr_table);
                    return self.declared_long(keys, id, named, declared, word, told);
                }
                let resolved = self.0.resolved(keys, TOKEN, resolved, declared);
                self.told_declared(keys, id, resolved, word, told)
            }
            DeclareVariant::CodecZenohUndeclToken(undecl) => {
                // The key the undeclaration names is the entry its view kept.
                let told = self.told_undeclared(
                    keys,
                    undecl.id,
                    undecl.wire_expr.as_option().map(ExtKeyexpr::kept),
                    peer_keyexpr_table,
                    composed,
                    told,
                );
                DeclareCame::moving(told)
            }
            _ => DeclareCame::NOTHING,
        }
    }

    /// `Self::read_token_view` for a declaration the copying receive decoded.
    #[cfg(all(feature = "codec-declare", feature = "alloc"))]
    fn read_token<PS: Storage, OS: Storage>(
        &mut self,
        keys: &P::Keys,
        body: &DeclareOwnedVariant,
        peer_keyexpr_table: MappingSpaces<'_, PS, OS>,
        word: TokenWord,
        told: &mut TokenTold<'_>,
    ) -> bool {
        match body {
            DeclareOwnedVariant::CodecZenohDeclToken(decl) => {
                // S9a — resolved into a bounded buffer: the fixed backing takes the declaration
                // without the heap.
                let mut composed = KeyexprBuf::new();
                let resolved = self.0.resolved(
                    keys,
                    TOKEN,
                    resolve_wireexpr_into(
                        &decl.keyexpr.body,
                        peer_keyexpr_table,
                        (&mut composed).into(),
                    ),
                    peer_keyexpr_table.declared_keys(),
                );
                let id = peer_keyexpr_table.sourced(TOKEN, decl.id);
                self.told_declared(keys, id, resolved, word, told).moved()
            }
            DeclareOwnedVariant::CodecZenohUndeclToken(undecl) => self.told_undeclared(
                keys,
                undecl.id,
                ExtKeyexpr::of_chain(crate::held_list::HeldList::entries(&undecl.extensions)),
                peer_keyexpr_table,
                (&mut KeyexprBuf::new()).into(),
                told,
            ),
            _ => false,
        }
    }

    /// [`Self::told_declared`] of a token on the key `named`, the two texts it is of, which the reading
    /// has no room to compose: joined where the rows' keys are for the call, and refused, as one past
    /// the bound of a composed key is, where that has no room.
    #[cfg(all(feature = "codec-declare", feature = "storage-profile"))]
    #[cold]
    #[inline(never)]
    fn declared_long(
        &mut self,
        keys: &P::Keys,
        id: u64,
        named: Option<(&str, &str)>,
        declared: crate::key_gate::DeclaredKeys<'_>,
        word: TokenWord,
        told: &mut TokenTold<'_>,
    ) -> DeclareCame {
        let long = named.and_then(|(base, rest)| keys.joined(base, rest));
        let resolved = long.as_ref().map(crate::key_arena::LongKey::as_str);
        let resolved = self.0.resolved(
            keys,
            TOKEN,
            resolved
                .ok_or(crate::wireexpr_resolve::KeyexprPastBound)
                .map(Some),
            declared,
        );
        let came = self.told_declared(keys, id, resolved, word, told);
        if let Some(long) = long {
            keys.give_back(long);
        }
        came
    }

    /// Bind the token declared under `id` on `resolved`, the key its wire expression resolved
    /// to, or why its declaration is not held when it did not (`RemoteDeclPeer::resolved`), by `word`,
    /// whose last entity id handed out its row keeps, and hand `told` its gain of the key: `told`'s
    /// answer, nothing for a repeat, a miss or a key outside the session's closed key set, which tell
    /// nothing, and refused for one the rows refused. Generic in no space of the frame, so every reading of a token binds it by
    /// one body.
    #[cfg(all(feature = "codec-declare", feature = "storage-profile"))]
    fn told_declared(
        &mut self,
        keys: &P::Keys,
        id: u64,
        resolved: Result<&str, crate::declare::remote::NotHeld>,
        word: TokenWord,
        told: &mut TokenTold<'_>,
    ) -> DeclareCame {
        let given = word.given;
        // S9a — a token the table has no room for, or none under the quota its creator stated
        // (or whose keyexpr is longer than a row's text, or whose key finds no room), is REFUSED
        // and counted, and is not announced to the subscribers: what they are told is what the
        // table holds, so a later `UndeclToken` can name it. The rows then miss it
        // (`RemoteDeclPeer::misses`), as they miss a token whose key did not resolve, marked here
        // once for every way; a repeat, which binds nothing either, refuses nothing.
        let resolved = match resolved {
            Ok(resolved) => resolved,
            Err(not_held) => {
                self.0.heard(keys, TOKEN, id);
                return match not_held {
                    crate::declare::remote::NotHeld::Missed(came) => {
                        self.0.miss(TOKEN);
                        came
                    }
                    // The first declaration of an id stands, as below.
                    crate::declare::remote::NotHeld::OutsideSet => DeclareCame::NOTHING,
                };
            }
        };
        let id = match self.bound_as(keys, id, resolved) {
            Ok(id) => id,
            Err(came) => return came,
        };
        // One of a group's member, which counts its ids anew where it starts again at its address, its
        // transport with no end this node hears.
        #[cfg(feature = "session-multicast")]
        let member = crate::wire_id::entity_sender(id) != 0;
        let said = super::remote::RowSaid::token(given);
        #[cfg(feature = "session-multicast")]
        let (id, marks) = if word.former && member {
            match self.held_former(keys, id, resolved, given, told) {
                Ok(id) => (id, super::remote::Marks::FORMER),
                Err(came) => return came,
            }
        } else {
            (id, super::remote::Marks::said(member))
        };
        #[cfg(feature = "session-multicast")]
        let said = said.marked(TOKEN, marks);
        let mut placed = DeclareCame::NOTHING;
        let bound = loop {
            match self.0.bind(keys, TOKEN, id, resolved, said) {
                Some(bound) => break bound,
                None => {
                    if !self.0.makes_room(keys, TOKEN) {
                        self.0.miss(TOKEN);
                        return DeclareCame::REFUSED;
                    }
                    placed = DeclareCame::IN_PLACE_OF_A_TOKEN;
                }
            }
        };
        // The first declaration of an id wins and a repeat is silent: firing again would tell an
        // application that counts presence that the same token appeared twice, and the bind kept
        // the row the retraction will name, said again where the peer is asked for all it declares.
        if bound.held {
            // Another key under it is refused as the repeat of an id zenoh-pico refuses is
            // (`vendor/zenoh-pico/src/session/liveliness.c` @
            // `ret = _z_keyexpr_equals(pkeyexpr, &ke) ? _Z_RES_OK : _Z_ERR_KEYEXPR_NOT_MATCH;`),
            // but of a group's member.
            if bound
                .row
                .is_some_and(|row| row.keyexpr.as_ref() != resolved)
            {
                // A `0` counts nothing: of two keys said by it the one a build holds by it stands,
                // which this word says nothing of.
                #[cfg(feature = "session-multicast")]
                if member {
                    if !super::remote::names_none(id) {
                        return DeclareCame::ID_HELD;
                    }
                    tell_other_key();
                    return DeclareCame::NOTHING;
                }
                tell_other_key();
            }
            #[cfg(feature = "session-multicast")]
            if member {
                let before = self.tokens(keys).find(id).map(|row| row.said);
                return DeclareCame::moving(self.said_again(keys, id, before, given, told));
            }
            self.0.heard(keys, TOKEN, id);
            return DeclareCame::NOTHING;
        }
        // The row now holds the key, which a context that keeps the sample may hold too.
        let held = bound
            .row
            .and_then(|row| crate::bounded::KeyBacking::held(&row.keyexpr));
        #[cfg(feature = "session-multicast")]
        let held =
            if member && !word.former && !held.is_some_and(crate::key_arena::KeyRef::said_by_one) {
                let before = self.0.takes_former(keys, id, resolved);
                if before.is_some() {
                    return placed
                        | DeclareCame::moving(self.said_again(keys, id, before, given, told));
                }
                let row = self.tokens(keys).find(id);
                row.and_then(|row| crate::bounded::KeyBacking::held(&row.keyexpr))
            } else {
                held
            };
        placed
            | DeclareCame::moving(told(
                LivelinessSampleKind::Put,
                resolved,
                held,
                id,
                Audience::EVERY,
            ))
    }

    /// The id the token `id` of a group's member on `resolved` is held under, a new one, where the life
    /// before may have said it: under no name of the one the member is in. Or what its declaration came
    /// to: a line of the member's that stands on the key is as sure as it was, and is told there after
    /// `given`, the last entity id handed out, where it was told gone.
    #[cfg(all(
        feature = "session-multicast",
        feature = "codec-declare",
        feature = "storage-profile"
    ))]
    #[cold]
    #[inline(never)]
    fn held_former(
        &mut self,
        keys: &P::Keys,
        id: u64,
        resolved: &str,
        given: crate::wire_id::EntityId,
        told: &mut TokenTold<'_>,
    ) -> Result<u64, DeclareCame> {
        let member = crate::wire_id::entity_sender(id);
        if let Some(stands) = self.0.token_on(keys, member, resolved) {
            return Err(DeclareCame::moving(
                self.turn(keys, stands, true, given, told),
            ));
        }
        self.0.free_nameless(keys, TOKEN, id).ok_or_else(|| {
            self.0.count_refused(keys, TOKEN);
            self.0.miss(TOKEN);
            DeclareCame::REFUSED
        })
    }

    /// The token of the row `id` of a group's member is said again after `given`, the last entity id
    /// handed out, of which its row, or the one it was held in before, said `before`: hand `told` its
    /// `Put` for those it is news to, and answer as `told` does, or `false` where it is to none
    /// ([`super::remote::RowSaid::said_again`]).
    #[cfg(all(
        feature = "session-multicast",
        feature = "codec-declare",
        feature = "storage-profile"
    ))]
    #[cold]
    #[inline(never)]
    fn said_again(
        &mut self,
        keys: &P::Keys,
        id: u64,
        before: Option<super::remote::RowSaid>,
        given: crate::wire_id::EntityId,
        told: &mut TokenTold<'_>,
    ) -> bool {
        let Some((now, to)) = before.map(|before| before.said_again(given, true)) else {
            return false;
        };
        self.says(keys, id, (now, LivelinessSampleKind::Put, to), told)
    }

    /// Unbind the token a retraction of `id` names and hand `told` its `Delete`, under the
    /// keyexpr the table held for the id or, for an id it never held, the one the retraction
    /// carries (`named` against `peer_keyexpr_table`): `told`'s answer, and `false` when it
    /// names no key, or a token told gone before.
    #[cfg(all(feature = "codec-declare", feature = "storage-profile"))]
    fn told_undeclared<'k, PS: Storage, OS: Storage>(
        &mut self,
        keys: &P::Keys,
        id: u64,
        named: Option<ExtKeyexpr<'k>>,
        peer_keyexpr_table: MappingSpaces<'k, PS, OS>,
        composed: KeyexprOut<'_>,
        told: &mut TokenTold<'_>,
    ) -> bool {
        // Read by its key where it is said by no id, or told under it where no row holds the id.
        const READS_KEY: bool = crate::caps::PEER_KEYS_RUN_LONGER
            && (TELLS_UNHELD_RETRACTION || cfg!(feature = "sourced-tokens"));
        if READS_KEY {
            let texts = named.and_then(|named| named.named(&peer_keyexpr_table));
            if let Some((base, rest)) = texts
                .filter(|(base, rest)| base.len().saturating_add(rest.len()) > KeyexprRow::CAPACITY)
            {
                let spaces = peer_keyexpr_table;
                return self.undeclared_long(keys, id, (base, rest), spaces, composed, told);
            }
        }
        self.told_undeclared_by(keys, id, named, peer_keyexpr_table, composed, told)
    }

    /// [`Self::told_undeclared`] of a retraction that carries the key `base` and `rest` are the two
    /// texts of, longer than a reading composes: joined, and kept as a row's key is, for the call, so
    /// the news of a token no row held is held by it.
    #[cfg(all(feature = "codec-declare", feature = "storage-profile"))]
    #[cold]
    #[inline(never)]
    fn undeclared_long<PS: Storage, OS: Storage>(
        &mut self,
        keys: &P::Keys,
        id: u64,
        (base, rest): (&str, &str),
        spaces: MappingSpaces<'_, PS, OS>,
        composed: KeyexprOut<'_>,
        told: &mut TokenTold<'_>,
    ) -> bool {
        let Some(long) = keys.joined(base, rest) else {
            return false;
        };
        let kept = keys.peer_key(long.as_str()).ok();
        let kept = kept.as_ref().and_then(crate::bounded::KeyBacking::held);
        let moved = self.told_undeclared_by(
            keys,
            id,
            Some(ExtKeyexpr::whole(long.as_str())),
            spaces,
            composed,
            &mut |kind, key, held, id, to| told(kind, key, held.or(kept), id, to),
        );
        keys.give_back(long);
        moved
    }

    /// [`Self::told_undeclared`] of a retraction whose key, where it carries one, is composed in
    /// `composed`.
    #[cfg(all(feature = "codec-declare", feature = "storage-profile"))]
    fn told_undeclared_by<'k, PS: Storage, OS: Storage>(
        &mut self,
        keys: &P::Keys,
        id: u64,
        named: Option<ExtKeyexpr<'k>>,
        peer_keyexpr_table: MappingSpaces<'k, PS, OS>,
        mut composed: KeyexprOut<'_>,
        told: &mut TokenTold<'_>,
    ) -> bool {
        let (id, removed) =
            self.unbind_undeclared(keys, id, named, peer_keyexpr_table, composed.lent());
        let (removed, to) = match removed {
            Some((key, said)) => match said.over() {
                Some(to) => (Some(key), to),
                None => return false,
            },
            None => (None, Audience::EVERY),
        };
        Self::retracted_key(removed.as_ref(), named, peer_keyexpr_table, composed).is_some_and(
            |key| {
                told(
                    LivelinessSampleKind::Delete,
                    key,
                    removed.as_ref().and_then(crate::bounded::KeyBacking::held),
                    id,
                    to,
                )
            },
        )
    }

    /// The next token of a lost link, unbound, its `Delete` written into `news`: the one of the
    /// lowest id, as [`Self::flush_on_link_loss_while`] retracts them, for a caller that hands it
    /// to the liveliness subscribers itself, one row at a time with the tables let go of. A link
    /// loss is a live event, so the news is not historical. `false` once none is left.
    #[cfg(feature = "storage-profile")]
    pub(crate) fn take_lost(
        &mut self,
        lent: crate::table_view::SetLent<'_, P::Keys>,
        news: &mut TokenNews,
    ) -> bool {
        self.take_gone(lent, news, false, None)
    }

    /// The next token gone with no word of its end, past the id `after` first, its row unbound and its
    /// `Delete` written into `news`: of those the peer did not say again in its answer where
    /// `unheard`, and of all a lost link's else. One told gone before is let go of and passed over.
    /// `false` once none is left, and the rows miss none.
    #[cfg(feature = "storage-profile")]
    fn take_gone(
        &mut self,
        lent: crate::table_view::SetLent<'_, P::Keys>,
        news: &mut TokenNews,
        unheard: bool,
        mut after: Option<u64>,
    ) -> bool {
        let (keys, link) = lent.parts();
        while let Some(id) = next_round(0..=u64::MAX, after, &|ids| {
            let gone = (self.tokens(keys)).least(ids, |row| !unheard || row.said.unheard(TOKEN));
            gone.map(|(id, _)| id)
        }) {
            after = Some(id);
            let Some(row) = self.0.unbind(keys, TOKEN, id) else {
                break;
            };
            let Some(to) = row.said.over() else {
                continue;
            };
            if (news.toward(to)).write(
                LivelinessSampleKind::Delete,
                row.keyexpr.as_ref(),
                crate::bounded::KeyBacking::held(&row.keyexpr),
                id,
                false,
                link,
            ) {
                return true;
            }
        }
        #[cfg(feature = "codec-declare")]
        if unheard {
            // One missed since the ask is missed still.
            let _ = self.0.answered(TOKEN);
            return false;
        }
        self.0.found_all(TOKEN);
        false
    }

    /// The token of the lowest id, taken out of the table: the order a lost link's tokens are
    /// retracted in, whether the rows are told at once or by a caller handed each. A token told gone
    /// before, as its node took it back over another link or with its member, is let go of and passed
    /// over.
    #[cfg(feature = "storage-profile")]
    fn unbind_lowest(&mut self, keys: &P::Keys) -> Option<(u64, crate::id_map::KeyText<P>)> {
        loop {
            let (id, _) = self.tokens(keys).least(0..=u64::MAX, |_| true)?;
            let row = self.0.unbind(keys, TOKEN, id)?;
            if !row.said.is_gone() {
                return Some((id, row.keyexpr));
            }
        }
    }

    /// [`LivelinessSubscriberTable::flush_peer_tokens_on_link_loss`] for a caller whose subscribers take a bounded
    /// number of samples at a time: before each token `room` says whether its `Delete` can be
    /// taken now, and the tokens left when it says no stay here for a later call, in the
    /// same order. How many were flushed, and whether none is left.
    pub(crate) fn flush_on_link_loss_while<L: LocalLivelinessSubscribers, X>(
        &mut self,
        lent: crate::table_view::SetLent<'_, P::Keys>,
        subs: &mut L,
        cx: &mut X,
        room: &mut dyn FnMut() -> bool,
    ) -> (usize, bool)
    where
        L::Sink: LivelinessDelivered<X, L::RowId>,
    {
        #[cfg(feature = "storage-profile")]
        {
            let (keys, face) = lent.parts();
            let from = NewsFrom {
                historical: false,
                face,
            };
            let mut flushed = 0usize;
            while self.count(keys) > 0 {
                if !room() {
                    return (flushed, false);
                }
                let Some((id, keyexpr)) = self.unbind_lowest(keys) else {
                    break;
                };
                // A link loss is a LIVE event — the peer's tokens are going
                // away NOW — so it reaches every matching slot regardless of
                // its history flag, exactly as the live `UndeclToken` fan does.
                tell_reached(
                    subs,
                    cx,
                    LivelinessSampleKind::Delete,
                    keyexpr.as_ref(),
                    crate::bounded::KeyBacking::held(&keyexpr),
                    id,
                    from,
                );
                flushed = flushed.saturating_add(1);
            }
            self.0.found_all(TOKEN);
            (flushed, true)
        }
        #[cfg(not(feature = "storage-profile"))]
        {
            let _ = (lent, subs, cx, room);
            (0, true)
        }
    }

    /// R311y790 — replay the peer tokens this session ALREADY knows to the one
    /// subscriber `interest_id` names, as `Put` samples. Returns how many were
    /// replayed. Called by [`register`](LivelinessSubscriberTable::register) for a `history = true`
    /// slot; both upstreams do exactly this at declare time — zenoh collects
    /// `state.remote_tokens` intersecting the new subscriber's keyexpr and
    /// calls its callback with an empty-payload `Put`
    /// (`zenoh/src/api/session.rs`
    /// @ `let known_tokens = if history {`), and zenoh-pico's
    /// `_z_liveliness_subscription_trigger_history` walks `zn->_remote_tokens`
    /// and does the same (`vendor/zenoh-pico/src/net/liveliness.c`
    /// @ `z_result_t _z_liveliness_subscription_trigger_history(`).
    ///
    /// The peer's CURRENT reply is NOT a substitute for this, which is why it
    /// is not merely a latency optimisation: a zenoh router suppresses
    /// re-declaring a token it has already declared to that face
    /// (`net/routing/hat/router/token.rs:127`), so a SECOND history subscriber
    /// on one wz session received an EMPTY history where both upstreams give
    /// it the full set — silently, since the responder still terminates the
    /// replay with its `Declare(DeclFinal)` and `history_complete` flips true.
    ///
    /// ONLY the named slot fires; this is deliberately not
    /// `tell` (a code span, not a link: that helper is
    /// private and a doc link to it is a broken one). The replay is
    /// owed to the subscriber that just declared — every other matching slot
    /// was already told about these tokens when they arrived live, and firing
    /// them again would report the same token appearing twice to an
    /// application that counts presence.
    ///
    /// The replay cannot double-fire against the peer's own CURRENT reply
    /// either: an inbound `DeclToken` for an id already in `peer_token_table`
    /// is dropped by the R311y769 first-declaration-wins guard in
    /// `dispatch_declare` (a code span, not a link: that method is gated on
    /// `all(codec-declare, alloc)` and the link breaks in builds without it).
    ///
    /// Replay order is by token id. That is a TEST-determinism choice and not
    /// a wire property — the same call the sibling
    /// [`flush_peer_tokens_on_link_loss`](LivelinessSubscriberTable::flush_peer_tokens_on_link_loss)
    /// records, and neither upstream's map order is defined.
    ///
    /// The BODY is `alloc`-gated, not the function (signature stability, the
    /// same shape as the sibling flush): `peer_token_table` is the wire-side
    /// resolution state and does not exist on the no-alloc control plane, so
    /// `0` is the honest answer there — nothing is known to replay.
    pub(crate) fn replay_known_tokens<L: LocalLivelinessSubscribers, X>(
        &self,
        lent: crate::table_view::SetLent<'_, P::Keys>,
        subs: &mut L,
        cx: &mut X,
        interest_id: u64,
    ) -> usize
    where
        L::Sink: LivelinessDelivered<X, L::RowId>,
    {
        let (keys, face) = lent.parts();
        // A row is replayed only the tokens of a face its links admit.
        if !subs.links_of(interest_id).admits(face) {
            return 0;
        }
        // S9a — replayed in ascending token id, one at a time, with nothing collected: each round
        // finds the lowest matching id above the last one fired.
        let mut replayed = 0usize;
        let mut after: Option<u64> = None;
        while let Some(token) = subs.pattern_of(interest_id).and_then(|pattern| {
            let pattern = AskedKey::new(pattern);
            self.next_known_token(keys, &pattern, crate::wire_id::EntityId::MAX, after)
        }) {
            let Some((id, row)) = subs.row_of(interest_id) else {
                break;
            };
            L::Sink::tell_held(
                cx,
                id,
                row,
                LivelinessSample {
                    kind: LivelinessSampleKind::Put,
                    keyexpr: token.key,
                    token_id: token.id,
                },
                token.held,
            );
            replayed = replayed.saturating_add(1);
            after = Some(token.id);
        }
        replayed
    }

    /// The token of this peer a walk of what the session knows on `pattern` reads next: the one
    /// of the lowest id above `after` (any, for `None`) whose keyexpr intersects it, of those bound
    /// after no entity id past `given`. `None` once there is none, and on a backing with no peer
    /// token table.
    pub(crate) fn next_known_token<'a>(
        &'a self,
        keys: &'a P::Keys,
        pattern: &AskedKey<'_>,
        given: crate::wire_id::EntityId,
        after: Option<u64>,
    ) -> Option<KnownToken<'a>> {
        #[cfg(feature = "storage-profile")]
        {
            // R2662 (open-debt item 763) — INTERSECTION. A TOKEN's keyexpr may itself be a
            // pattern: `local_token.rs` @ `pub fn register` constrains only the id, the byte
            // length and the table capacity, and upstream's `declare_token` takes a
            // `TryIntoKeyExpr` with no wildcard refusal either. Reading the token keyexpr as a
            // LITERAL key would mean a subscriber on `demo/a` never saw a token declared on
            // `demo/*`. On the fixed backing an over-deep TOKEN keyexpr is skipped rather than
            // intersected truncated: the matcher applies the chunk bound itself, the same refusal
            // `tell` gets from it.
            let from = match after {
                Some(last) => last.checked_add(1)?,
                None => 0,
            };
            let next = self.tokens(keys).least(from..=u64::MAX, |row| {
                row.said.stands(given) && pattern.meets(row.keyexpr.as_ref())
            });
            next.map(|(id, row)| KnownToken::of_row(id, &row.keyexpr))
        }
        #[cfg(not(feature = "storage-profile"))]
        {
            let _ = (keys, pattern, given, after);
            None
        }
    }

    /// [`LivelinessSubscriberTable::dispatch_messages`], skipping any `Declare` whose outer
    /// `interest_id` a caller CLAIMS.
    ///
    /// A liveliness GET's replies are interest_id-tagged and match this
    /// registry's keyexpr patterns just as an unsolicited declaration does, so
    /// without this filter a snapshot fires every matching subscription: the
    /// application is told a token "came alive" at the instant of its own
    /// unrelated query, and the token enters the peer table as if it had been
    /// announced. zenoh routes such a declare to the query and `return`s
    /// before both (`zenoh/src/api/session.rs`
    /// @ `query.callback.call(reply);`).
    ///
    /// THE CLAIM IS PER-ID, NOT PER-SOLICITATION, and that distinction is the
    /// whole of the rule: a HISTORY subscriber's own CURRENT replay is
    /// interest_id-tagged too, and it must arrive. Only an id a pending GET
    /// still owns is skipped.
    ///
    /// The two entry points share ONE body: `dispatch_messages` is this with a
    /// closure that claims nothing.
    #[cfg(feature = "alloc")]
    pub(crate) fn dispatch_messages_unclaimed<
        'a,
        L: LocalLivelinessSubscribers,
        X,
        PS: Storage,
        OS: Storage,
    >(
        &mut self,
        lent: crate::table_view::SetLent<'_, P::Keys>,
        subs: &mut L,
        cx: &mut X,
        messages: &[NetworkMessage],
        peer_keyexpr_table: impl Into<MappingSpaces<'a, PS, OS>>,
        claimed: &dyn Fn(u64) -> bool,
    ) where
        L::Sink: LivelinessDelivered<X, L::RowId>,
    {
        let peer_keyexpr_table = peer_keyexpr_table.into();
        // As the table and `claimed` below: consumed only by the `Declare` arm.
        #[cfg(not(feature = "codec-declare"))]
        let _ = (lent, &subs, &cx);
        // R311q — `peer_keyexpr_table` is only consumed inside the
        // cfg-gated `NetworkMessage::Declare` arm below; the
        // explicit `let _ = ...` on the codec-declare-OFF build
        // silences the unused-variable lint without changing the
        // signature (signature-stability principle: dispatch_messages
        // keeps the same shape across builds so caller-side glue
        // need not feature-detect).
        //
        // `claimed` is in the same position and gets the same treatment
        // rather than an `#[allow(unused_variables)]` on the parameter: a
        // per-parameter allow would keep silencing the lint if a later
        // change stopped reading it in the codec-declare build too.
        #[cfg(not(feature = "codec-declare"))]
        let _ = (peer_keyexpr_table, claimed);
        for message in messages {
            match message {
                // R311q — `NetworkMessage::Declare` is cfg-gated on
                // `codec-declare` (the variant disappears entirely when
                // the feature is off); the inner-codec dispatch arm
                // here gates on the same feature so a feature-OFF
                // build elides the Declare path while still handling
                // `Interest` for history-complete marking. When
                // codec-declare is OFF no peer-side declarations can
                // be decoded into NetworkMessage::Declare, so dropping
                // the arm matches the wire reality.
                #[cfg(feature = "codec-declare")]
                NetworkMessage::Declare(decl) => {
                    // The GET's claim: this declare answers a pending
                    // liveliness snapshot, so it is not this registry's — not
                    // its Put fan, and not its history-complete marker either
                    // (a GET's DeclFinal terminates the GET, not a
                    // subscriber's replay).
                    if decl.interest_id.as_option().copied().is_some_and(claimed) {
                        continue;
                    }
                    // R311y1 — `dispatch_declare` is the keyexpr-matched
                    // token FAN (DeclToken/UndeclToken -> Put/Delete, matched
                    // by the subscriber's keyexpr pattern). The DeclFinal
                    // completion below is a DISTINCT correlation model —
                    // matched by `interest_id`, not keyexpr — so it stays in
                    // this message demux rather than folding into
                    // `dispatch_declare`. This is a deliberate NON-mirror of
                    // the liveliness-get registry's single-key envelope
                    // dispatch (get is interest_id-only); conflating the two
                    // correlation models here would lose separation, not gain
                    // symmetry.
                    // R2359 — the outer `interest_id` is what makes a
                    // declaration HISTORICAL: it is set only when the token
                    // answers a CURRENT interest. Derived from the envelope
                    // here (the one place that holds it) rather than passed as
                    // a literal, which is upstream's own derivation —
                    // `zenoh/src/api/session.rs` @ `msg.interest_id.is_some(),`.
                    // The claimed-id filter above has already removed the ids a
                    // pending GET owns, so what survives to here and carries an
                    // id other than the initial interest's is a SUBSCRIBER's own
                    // CURRENT replay (`crate::extbound::answers_current_interest`).
                    self.dispatch_declare_historical(
                        lent,
                        subs,
                        cx,
                        &decl.body,
                        peer_keyexpr_table,
                        crate::extbound::answers_current_interest(
                            decl.interest_id.as_option().copied(),
                        ),
                    );
                    // R311xx — the responder terminates a CURRENT replay
                    // with `Declare(DeclFinal)` carrying our `interest_id`
                    // (the declarer-side `LocalTokenRegistry` stages it via
                    // `LentDeclaration::FinalReply`; pico
                    // `_z_interest_process_declare_final`, interest.c:508),
                    // NOT an `Interest(Final)`. Flip history-complete for
                    // the matching history-subscriber slot — the
                    // `slot.history` guard in `history_complete` keeps the
                    // flag meaningful only for history-enabled subscribers.
                    if let Some(interest_id) = decl.interest_id.as_option().copied() {
                        if matches!(decl.body, DeclareOwnedVariant::CodecZenohDeclFinal(_)) {
                            subs.mark_history_complete(interest_id);
                        }
                    }
                }
                // R311xx — an inbound `Interest` is the responder's
                // concern (`local_token::answer`), not
                // the subscriber's; the CURRENT-replay completion arrives
                // as the `Declare(DeclFinal)` handled above. Ignored here.
                _ => {}
            }
        }
    }

    /// One record lent where its frame lies: a Declare judged by the same three rules as the
    /// owned one (a GET's claim, the historical flag the envelope's `interest_id` gives, and the
    /// history-complete marker a CURRENT replay's `DeclFinal` is); a record of any other kind is
    /// another plane's. What a dispatch that tells the record's kind hands a Declare to.
    // Out of line, for the stack: the observer's fan (`SlotObserverOf::dispatch_event_among`)
    // calls each plane in turn, and each plane's temporaries stay in a frame of its own.
    #[inline(never)]
    #[cfg(all(feature = "storage-profile", feature = "codec-declare"))]
    pub(crate) fn dispatch_record_unclaimed<
        'a,
        L: LocalLivelinessSubscribers,
        X,
        PS: Storage,
        OS: Storage,
    >(
        &mut self,
        lent: crate::table_view::SetLent<'_, P::Keys>,
        subs: &mut L,
        cx: &mut X,
        record: &crate::driver_loop::InPlaceRecord<'_, '_>,
        peer_keyexpr_table: impl Into<MappingSpaces<'a, PS, OS>>,
        claimed: &dyn Fn(u64) -> bool,
    ) where
        L::Sink: LivelinessDelivered<X, L::RowId>,
    {
        let Some(decl) = record.declare() else {
            return;
        };
        if decl.interest_id.as_option().copied().is_some_and(claimed) {
            return;
        }
        self.dispatch_declare_view_historical(
            lent,
            subs,
            cx,
            &decl.body,
            MappingSpaces::from_sender(peer_keyexpr_table.into(), record.sender()),
            crate::extbound::answers_current_interest(decl.interest_id.as_option().copied()),
        );
        if let Some(interest_id) = decl.interest_id.as_option().copied() {
            if matches!(decl.body, DeclareVariant::CodecZenohDeclFinal(_)) {
                subs.mark_history_complete(interest_id);
            }
        }
    }
}

/// R311gb-3d — AP / `alloc`-profile convenience constructor (the
/// `BoxedLivelinessSampleSink` instantiation only). The no-`alloc`
/// profile uses [`with_sink_backing`](LivelinessSubscriberRegistry::with_sink_backing)
/// + a consumer-supplied sink.
#[cfg(feature = "alloc")]
impl LivelinessSubscriberRegistry<BoxedLivelinessSampleSink> {
    /// New empty AP registry backed by heap-boxed closures. The inferring
    /// shorthand for
    /// [`with_sink_backing`](LivelinessSubscriberRegistry::with_sink_backing):
    /// `LivelinessSubscriberRegistry::new()` fixes
    /// `C = BoxedLivelinessSampleSink`.
    pub fn new() -> Self {
        Self::with_sink_backing()
    }
}

// R311gb (Track 2) — test gate now explicit (was inherited from the
// module's `codec-declare` gate); exercises `dispatch_declare` (owned
// `DeclareOwnedVariant`), now `all(codec-declare, alloc)`-gated.
#[cfg(all(test, feature = "alloc", feature = "codec-declare"))]
mod tests {
    //! R311ds — behavioural tests migrated here from the
    //! wz-runtime-tokio `declare/liveliness_subscriber.rs` shell
    //! (R311dr-wider-tests carry closure). The shell gated on
    //! `liveliness-subscriber + codec-declare`; here the whole module
    //! is `codec-declare`-gated, so a plain `#[cfg(test)]` suffices.
    //! `Arc<Mutex<…>>` sample-sink capture uses `std` under
    //! `#[cfg(test)]` per the wz-codecs sibling-crate convention;
    //! production stays no_std.

    use super::*;
    use alloc::boxed::Box;
    use alloc::string::{String, ToString};
    use alloc::vec;
    use alloc::vec::Vec;
    use core::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::{Arc, Mutex};

    use crate::transport_profile::owned::DeclareOwnedVariant;
    use hashbrown::HashMap;
    use wz_codecs::lent::{Interest, InterestBody, Wireexpr, WireexprLocal, WireexprVariant};

    /// A token the peer's rows refuse past their quota leaves them missing it, which the tokens'
    /// view reports, until the link's loss flushes them; a repeat of a held id is no refusal and
    /// misses nothing. The refused token is told to no subscriber: a router retracts a token by
    /// its id alone (`zenoh/src/net/routing/hat/client/token.rs` @
    /// `ext_wire_expr: WireExprType::null(),`), so one told without its row could never be told
    /// gone. The CONTROL is the rows before the refusal, the repeat among them. Turned red by a
    /// refusal that leaves the rows read as whole (`RemoteTokens::told_declared`), a repeat read
    /// as a miss, or a flush that keeps the miss (`RemoteTokens::flush_on_link_loss_while`).
    // The subscriber's key is a pattern.
    #[cfg(all(
        feature = "storage-profile",
        feature = "alloc",
        feature = "keyexpr-wildcard-double"
    ))]
    #[test]
    fn a_token_refused_past_the_quota_is_missed_until_the_link_is_lost() {
        use crate::limit_binding::Quota;
        use crate::limits::SessionLimits;
        let mut limits = SessionLimits::defaults();
        if limits.select_max_remote_decls(Quota::at_most(1)).is_err() {
            // A build whose domain is one value states no lower quota.
            return;
        }
        let mut reg = LivelinessSubscriberRegistry::new();
        reg.limit_peer_to(limits.max_remote_decls_held());
        let told: Arc<Mutex<Vec<_>>> = Arc::new(Mutex::new(Vec::new()));
        reg.register(1, "liveliness/**", false, make_subscriber(told.clone()))
            .expect("room for one subscriber");
        let declare = |reg: &mut LivelinessSubscriberRegistry<BoxedLivelinessSampleSink>,
                       id: u64,
                       keyexpr: &str| {
            reg.dispatch_declare(
                &DeclareOwnedVariant::CodecZenohDeclToken(decl_token(id, 0, Some(keyexpr))),
                &HashMap::new(),
            );
        };
        declare(&mut reg, 1, "liveliness/held");
        declare(&mut reg, 1, "liveliness/again");
        assert!(
            !reg.peer().misses(),
            "CONTROL: a held token and a repeat of its id miss nothing"
        );
        declare(&mut reg, 2, "liveliness/refused");
        assert_eq!(
            (reg.peer_token_count(), reg.peer_token_refusals()),
            (1, 1),
            "(tokens held, refusals)"
        );
        assert!(reg.peer().misses(), "the refused token is missed");
        assert_eq!(
            *told.lock().unwrap(),
            [(LivelinessSampleKind::Put, "liveliness/held".to_string(), 1)],
            "the held token alone is told"
        );
        assert_eq!(reg.flush_peer_tokens_on_link_loss(), 1);
        assert!(
            !reg.peer().misses(),
            "the link's loss leaves the rows missing nothing"
        );
    }

    /// A token a peer declares by its keyexpr is held under an id past every such id held; once
    /// the greatest id there is is held, none is left past it, and the token is refused rather
    /// than held under an id another token has, which the rows then miss. Turned red by a refusal
    /// that leaves the rows read as whole (`RemoteTokens::bound_as`).
    #[cfg(all(feature = "storage-profile", feature = "sourced-tokens"))]
    #[test]
    fn a_keyexpr_token_past_the_last_sourced_id_is_refused() {
        let mut reg = LivelinessSubscriberRegistry::new();
        for (id, keyexpr) in [(u64::MAX, "liveliness/last"), (0, "liveliness/new")] {
            assert!(
                !reg.peer().misses(),
                "CONTROL: nothing refused before {keyexpr}"
            );
            reg.dispatch_declare(
                &DeclareOwnedVariant::CodecZenohDeclToken(decl_token(id, 0, Some(keyexpr))),
                &HashMap::new(),
            );
        }
        assert!(reg.peer().misses(), "the refused token is missed");
        let held: Vec<(u64, String)> = reg
            .peer()
            .iter()
            .map(|(id, keyexpr)| (id, keyexpr.to_string()))
            .collect();
        assert_eq!(held, [(u64::MAX, "liveliness/last".to_string())]);
    }

    /// A peer's token is a row of its remote declarations of the token kind, bound by the one
    /// body every kind of a peer's declarations shares: its keyexpr kept, its completeness
    /// `false`, and a repeat of its id silent, the row kept as it was. The CONTROL is the token
    /// read through the tokens' own iterator. Turned red by a token kept apart from the remote
    /// declarations' rows (`RemoteTokens::tokens`), bound with another completeness
    /// (`RemoteDeclPeer::bind`), or a repeat that rebinds the id (`RemoteTokens::bound_as`).
    #[cfg(all(feature = "storage-profile", feature = "alloc"))]
    #[test]
    fn a_peer_token_is_a_row_of_the_peers_remote_declarations() {
        let mut reg = LivelinessSubscriberRegistry::new();
        for keyexpr in ["liveliness/a", "liveliness/b"] {
            reg.dispatch_declare(
                &DeclareOwnedVariant::CodecZenohDeclToken(decl_token(7, 0, Some(keyexpr))),
                &HashMap::new(),
            );
        }
        let held: Vec<(u64, String)> = reg
            .peer()
            .iter()
            .map(|(id, keyexpr)| (id, keyexpr.to_string()))
            .collect();
        assert_eq!(
            held,
            [(7, "liveliness/a".to_string())],
            "CONTROL: the first declaration of an id wins"
        );
        let rows: Vec<(u64, String, bool)> = reg
            .peer
            .iter_declared_info(&reg.keys, TOKEN)
            .map(|(id, keyexpr, complete)| (id, keyexpr.to_string(), complete))
            .collect();
        assert_eq!(rows, [(7, "liveliness/a".to_string(), false)]);
        assert_eq!(reg.peer.declared_count(&reg.keys, TOKEN), 1);
    }

    /// A token taken for a caller that tells it later has the key its frame does not hold whole
    /// composed in the caller's room, which a session holds one of, and the news keeps the key past
    /// the room's next use. The CONTROL is a key the frame holds whole, which writes nothing in the
    /// room. Turned red by a buffer of the reading call's own (`RemoteTokens::read_token_view`).
    #[cfg(feature = "storage-profile")]
    #[test]
    fn a_taken_tokens_key_is_composed_in_the_callers_room() {
        use wz_codecs::lent::{DeclToken, Declare, DeclareVariant as LentVariant};
        let mut peers = crate::peer_tables::PeerTables::<crate::bounded::Static>::boxed_static();
        let mut aliases: HashMap<u64, String> = HashMap::new();
        aliases.insert(3, "liveliness/base".to_string());
        let mut room = KeyexprRow::new_static();
        for (id, base, suffix, composed, key) in [
            (1, 0, "liveliness/whole", "", "liveliness/whole"),
            (2, 3, "/x", "liveliness/base/x", "liveliness/base/x"),
        ] {
            let wire = Declare {
                body: LentVariant::CodecZenohDeclToken(DeclToken {
                    id,
                    keyexpr: Wireexpr {
                        body: WireexprVariant::WireexprLocal(WireexprLocal {
                            id: base,
                            suffix_len: Some(suffix.len() as u64).into(),
                            suffix: Some(
                                sce_forge_runtime::codec::Text::try_from(suffix)
                                    .expect("a key's text"),
                            )
                            .into(),
                        }),
                    },
                    ..Default::default()
                }),
                ..Default::default()
            }
            .encode_to_vec();
            let declare = wz_codecs::declare::DeclareView::decode(
                &mut sce_forge_runtime::codec::SceCursor::new(&wire),
            )
            .expect("it decodes");
            let mut news = TokenNews::default();
            let mut tokens = peers.views_mut().remote.into_tokens();
            let came = tokens.take_token_view(
                &declare.body,
                &aliases,
                false,
                (&mut room).into(),
                &mut news,
            );
            assert_eq!(came, DeclareCame::MOVED, "token {id}");
            assert_eq!(room.as_str(), composed, "token {id}");
            assert_eq!(news.sample().keyexpr, key, "token {id}");
        }
    }

    /// A token taken for a caller that tells it later is said to be refused where the rows counted
    /// it, and for no other that leaves no news: not for a repeat, nor for one whose key does not
    /// resolve. With none to hear it the same tokens are bound and refused, and none leaves news.
    /// The CONTROL is the rows' own count, read about each. Turned red by a refusal answered as no
    /// news alone (`RemoteTokens::told_declared`), by a miss answered as one, or by news written
    /// for none (`TokenNews::heard`).
    #[cfg(feature = "storage-profile")]
    #[test]
    fn a_taken_token_is_said_refused_where_the_rows_counted_it() {
        use crate::limit_binding::Quota;
        use wz_codecs::lent::{DeclToken, Declare, DeclareVariant as LentVariant};
        let mut limits = crate::limits::SessionLimits::defaults();
        if limits.select_max_remote_decls(Quota::at_most(1)).is_err() {
            // A build whose domain is one value states no lower quota.
            return;
        }
        for heard in [true, false] {
            let mut peers =
                crate::peer_tables::PeerTables::<crate::bounded::Static>::boxed_static();
            let aliases: HashMap<u64, String> = HashMap::new();
            let mut room = KeyexprRow::new_static();
            peers
                .views_mut()
                .remote
                .into_tokens()
                .limit_to(limits.max_remote_decls_held());
            for (step, (id, base, came, counted)) in [
                (
                    1,
                    0,
                    if heard {
                        DeclareCame::MOVED
                    } else {
                        DeclareCame::NOTHING
                    },
                    0,
                ),
                (1, 0, DeclareCame::NOTHING, 0),
                (2, 9, DeclareCame::UNKNOWN_NUMBER, 0),
                (3, 0, DeclareCame::REFUSED, 1),
            ]
            .into_iter()
            .enumerate()
            {
                let suffix = "liveliness/token";
                let wire = Declare {
                    body: LentVariant::CodecZenohDeclToken(DeclToken {
                        id,
                        keyexpr: Wireexpr {
                            body: WireexprVariant::WireexprLocal(WireexprLocal {
                                id: base,
                                suffix_len: Some(suffix.len() as u64).into(),
                                suffix: Some(
                                    sce_forge_runtime::codec::Text::try_from(suffix)
                                        .expect("a key's text"),
                                )
                                .into(),
                            }),
                        },
                        ..Default::default()
                    }),
                    ..Default::default()
                }
                .encode_to_vec();
                let declare = wz_codecs::declare::DeclareView::decode(
                    &mut sce_forge_runtime::codec::SceCursor::new(&wire),
                )
                .expect("it decodes");
                let mut tokens = peers.views_mut().remote.into_tokens();
                let mut news = TokenNews::default();
                news.heard(heard);
                let answer = tokens.take_token_view(
                    &declare.body,
                    &aliases,
                    false,
                    (&mut room).into(),
                    &mut news,
                );
                assert_eq!(answer, came, "heard {heard}, step {step}");
                assert_eq!(
                    tokens.shared().refusals(),
                    counted,
                    "CONTROL: heard {heard}, step {step}"
                );
            }
        }
    }
    use wz_session_core_test_support::*;

    use crate::network_message::NetworkMessage;

    /// R2359 — a `Declare` envelope with the outer `interest_id` under the
    /// test's control. That field is the ONLY thing separating a historical
    /// declaration from a live one, and none of the `declare_envelope_*`
    /// helpers in the shared support crate can set it (they all hardcode
    /// `None`), so the wire-side history gate cannot be driven without it.
    fn declare_envelope_with_interest(
        body: DeclareOwnedVariant,
        interest_id: Option<u64>,
    ) -> crate::transport_profile::owned::DeclareOwned {
        wz_codecs::declare::DeclareOwned {
            header: 0,
            interest_id: interest_id.into(),
            extensions: Default::default(),
            body,
        }
    }

    fn make_subscriber(
        capture: Arc<Mutex<Vec<(LivelinessSampleKind, String, u64)>>>,
    ) -> BoxedLivelinessSampleSink {
        BoxedLivelinessSampleSink::new(move |sample: LivelinessSample<'_>| {
            capture.lock().unwrap().push((
                sample.kind,
                sample.keyexpr.to_string(),
                sample.token_id,
            ));
        })
    }

    #[test]
    fn new_registry_starts_empty() {
        let reg = LivelinessSubscriberRegistry::new();
        assert_eq!(reg.slot_count(), 0);
        assert_eq!(reg.peer_token_count(), 0);
        assert!(reg.keyexpr(0).is_none());
        assert!(!reg.history_complete(0));
    }

    #[test]
    fn register_then_unregister_clears_slot() {
        let mut reg = LivelinessSubscriberRegistry::new();
        let sink: Arc<Mutex<Vec<_>>> = Arc::new(Mutex::new(Vec::new()));
        assert!(reg
            .register(7, "liveliness/dev", false, make_subscriber(sink.clone()))
            .unwrap());
        assert_eq!(reg.slot_count(), 1);
        assert_eq!(reg.keyexpr(7), Some("liveliness/dev"));
        assert!(reg.unregister(7));
        assert_eq!(reg.slot_count(), 0);
        assert!(!reg.unregister(7), "double-unregister is idempotent");
    }

    /// R311y740 (N37) — the own-space WITNESS for the liveliness-SUBSCRIBER
    /// plane. Distinct from the declarer plane's witness even though both
    /// ingest `DeclToken`: this registry resolves the keyexpr and then MATCHES
    /// it against registered patterns, so a wrong-space read changes which
    /// slot fires, not merely what string it carries.
    ///
    /// THE DISCRIMINATOR is the collision plus two disjoint patterns: id 7
    /// resolves `ours/dev` in our space and `theirs/dev` in the peer's, and a
    /// slot is registered for each. Reading the wrong space fires the OTHER
    /// subscriber.
    #[test]
    fn an_own_space_alias_resolves_in_our_space_on_the_liveliness_subscriber_plane() {
        let mut reg = LivelinessSubscriberRegistry::new();
        let ours: Arc<Mutex<Vec<_>>> = Arc::new(Mutex::new(Vec::new()));
        let theirs: Arc<Mutex<Vec<_>>> = Arc::new(Mutex::new(Vec::new()));
        reg.register(1, "ours/dev", false, make_subscriber(ours.clone()))
            .unwrap();
        reg.register(2, "theirs/dev", false, make_subscriber(theirs.clone()))
            .unwrap();

        let mut peer = HashMap::new();
        peer.insert(7u64, "theirs/dev".to_string());
        let mut own: HashMap<crate::wire_id::ExprId, String> = HashMap::new();
        own.insert(7, "ours/dev".to_string());

        let body = DeclareOwnedVariant::CodecZenohDeclToken(decl_token_nonlocal(42, 7, None));
        reg.dispatch_declare(&body, MappingSpaces::with_own(&peer, &own));

        assert_eq!(
            ours.lock().unwrap().len(),
            1,
            "an M=0 alias names OUR space; id 7 is `ours/dev` there",
        );
        assert_eq!(
            theirs.lock().unwrap().len(),
            0,
            "reading the peer's space for an M=0 alias would have fired this \
             subscriber instead",
        );
    }

    /// ANTI-VACUITY twin: with only the peer's space the same record fires
    /// NEITHER slot — so the witness above measures the installed own space,
    /// not merely that some table held id 7.
    #[test]
    fn without_an_own_space_the_liveliness_subscriber_plane_refuses_the_same_alias() {
        let mut reg = LivelinessSubscriberRegistry::new();
        let ours: Arc<Mutex<Vec<_>>> = Arc::new(Mutex::new(Vec::new()));
        let theirs: Arc<Mutex<Vec<_>>> = Arc::new(Mutex::new(Vec::new()));
        reg.register(1, "ours/*", false, make_subscriber(ours.clone()))
            .unwrap();
        reg.register(2, "theirs/*", false, make_subscriber(theirs.clone()))
            .unwrap();

        let mut peer = HashMap::new();
        peer.insert(7u64, "theirs/dev".to_string());

        let body = DeclareOwnedVariant::CodecZenohDeclToken(decl_token_nonlocal(42, 7, None));
        reg.dispatch_declare(&body, &peer);

        assert_eq!(ours.lock().unwrap().len(), 0);
        assert_eq!(
            theirs.lock().unwrap().len(),
            0,
            "with no own space an M=0 alias must refuse -- never fall back to \
             the peer's table",
        );
    }

    #[test]
    fn duplicate_register_rejected() {
        let mut reg = LivelinessSubscriberRegistry::new();
        let sink: Arc<Mutex<Vec<_>>> = Arc::new(Mutex::new(Vec::new()));
        assert!(reg
            .register(7, "a", false, make_subscriber(sink.clone()))
            .unwrap());
        assert!(
            !reg.register(7, "b", false, make_subscriber(sink.clone()))
                .unwrap(),
            "second register on same interest_id must reject"
        );
        assert_eq!(reg.keyexpr(7), Some("a"), "first registration retained");
    }

    #[cfg(feature = "keyexpr-wildcard-single")]
    #[test]
    fn decl_token_dispatches_put_sample_on_pattern_match() {
        let mut reg = LivelinessSubscriberRegistry::new();
        let sink: Arc<Mutex<Vec<_>>> = Arc::new(Mutex::new(Vec::new()));
        reg.register(1, "liveliness/*", false, make_subscriber(sink.clone()))
            .unwrap();

        let body =
            DeclareOwnedVariant::CodecZenohDeclToken(decl_token(42, 0, Some("liveliness/dev42")));
        reg.dispatch_declare(&body, &HashMap::new());

        let captured = sink.lock().unwrap().clone();
        assert_eq!(captured.len(), 1);
        assert_eq!(captured[0].0, LivelinessSampleKind::Put);
        assert_eq!(captured[0].1, "liveliness/dev42");
        assert_eq!(captured[0].2, 42);
        assert_eq!(reg.peer_token_count(), 1);
    }

    /// R2662 (open-debt item 763) — A TOKEN DECLARED ON A WILDCARD REACHES A
    /// CONCRETE LIVELINESS SUBSCRIBER, which is the half of item 763 that could
    /// not be settled by reading a signature.
    ///
    /// The item recorded these two fan paths as "유력하되 미확정" — probable but
    /// unconfirmed — because the open question was REACHABILITY, not shape: can
    /// a token keyexpr carry a wildcard at all? It can, and this test is the
    /// construction that says so rather than an argument from
    /// `declare_token`'s signature. `local_token.rs` @ `pub fn register`
    /// constrains the token id, the keyexpr BYTE LENGTH and the table capacity
    /// — and nothing else; upstream's `declare_token` takes an unconstrained
    /// `TryIntoKeyExpr` likewise. So `liveliness/*` is a declarable token, and
    /// a one-sided match that reads the TOKEN keyexpr as a literal key would
    /// hide it from a subscriber on the concrete `liveliness/dev42`.
    ///
    /// ⛔ NOTE THE DIRECTION, which is the mirror of the test above it. There
    /// the SUBSCRIBER holds the wildcard (`liveliness/*`) and the token is
    /// concrete; that case always worked, because the wildcard sat on the side
    /// the one-sided matcher treats as a pattern. Here they are swapped. One
    /// test passing while the other could not is exactly what a one-sided
    /// predicate looks like from outside.
    #[cfg(feature = "keyexpr-wildcard-single")]
    #[test]
    fn decl_token_on_a_wildcard_reaches_a_concrete_subscriber() {
        let mut reg = LivelinessSubscriberRegistry::new();
        let sink: Arc<Mutex<Vec<_>>> = Arc::new(Mutex::new(Vec::new()));
        reg.register(1, "liveliness/dev42", false, make_subscriber(sink.clone()))
            .unwrap();

        // The TOKEN carries the wildcard this time.
        let body =
            DeclareOwnedVariant::CodecZenohDeclToken(decl_token(42, 0, Some("liveliness/*")));
        reg.dispatch_declare(&body, &HashMap::new());

        let captured = sink.lock().unwrap().clone();
        assert_eq!(
            captured.len(),
            1,
            "`liveliness/*` intersects the subscriber `liveliness/dev42`, so the \
             token must be delivered; 0 here is the one-sided match this round \
             replaced"
        );
        assert_eq!(captured[0].0, LivelinessSampleKind::Put);
        assert_eq!(captured[0].1, "liveliness/*");
        assert_eq!(captured[0].2, 42);
    }

    /// R2662 (open-debt item 763) — THE REPLAY PATH'S OWN WITNESS. The two
    /// tests around this one both reach `tell` via
    /// `dispatch_declare`; `replay_known_tokens` is a SECOND fan with its own
    /// matcher call, and a test that never enters it would leave half the
    /// migration unwitnessed while looking complete.
    ///
    /// A history subscriber declared AFTER a wildcard token is already known
    /// must be replayed it. Before this round the replay compared the slot
    /// pattern against the stored token keyexpr as a LITERAL, so the concrete
    /// subscriber was owed nothing.
    #[cfg(feature = "keyexpr-wildcard-single")]
    #[test]
    fn a_history_subscriber_is_replayed_a_wildcard_token_it_intersects() {
        let mut reg = LivelinessSubscriberRegistry::new();
        // The token is known BEFORE any subscriber exists, so the only way it
        // can be delivered is the replay.
        reg.dispatch_declare(
            &DeclareOwnedVariant::CodecZenohDeclToken(decl_token(7, 0, Some("liveliness/*"))),
            &HashMap::new(),
        );
        reg.dispatch_declare(
            &DeclareOwnedVariant::CodecZenohDeclToken(decl_token(8, 0, Some("other/*"))),
            &HashMap::new(),
        );

        let sink: Arc<Mutex<Vec<_>>> = Arc::new(Mutex::new(Vec::new()));
        reg.register(1, "liveliness/dev42", true, make_subscriber(sink.clone()))
            .unwrap();

        let replayed = sink.lock().unwrap().clone();
        assert_eq!(
            replayed,
            vec![(LivelinessSampleKind::Put, "liveliness/*".to_string(), 7)],
            "the history subscriber is owed the wildcard token it INTERSECTS \
             (id 7) and not the one it does not (id 8); an empty vec here is \
             the one-sided match this round replaced"
        );
    }

    /// R2662 — the ANTI-VACUITY twin: a wildcard token that does NOT cover the
    /// subscriber still reaches nobody. Without this, a predicate that answered
    /// `true` unconditionally would satisfy the test above.
    #[test]
    fn a_wildcard_token_outside_the_subscribers_space_reaches_nobody() {
        let mut reg = LivelinessSubscriberRegistry::new();
        let sink: Arc<Mutex<Vec<_>>> = Arc::new(Mutex::new(Vec::new()));
        reg.register(1, "liveliness/dev42", false, make_subscriber(sink.clone()))
            .unwrap();

        let body = DeclareOwnedVariant::CodecZenohDeclToken(decl_token(43, 0, Some("other/*")));
        reg.dispatch_declare(&body, &HashMap::new());

        assert!(
            sink.lock().unwrap().is_empty(),
            "`other/*` does not intersect `liveliness/dev42`; intersection must \
             not mean 'fires for any wildcard'"
        );
    }

    /// R311y790 — THE HEADLINE WITNESS. A history subscriber declared while
    /// the session already knows remote tokens is replayed them as `Put`s at
    /// declare time, as both upstreams do (zenoh `api/session.rs:1768-1801`,
    /// pico `net/liveliness.c:133-166`).
    ///
    /// The SECOND subscriber is the shape that actually broke: a zenoh router
    /// suppresses re-declaring a token it has already declared to that face
    /// (`hat/router/token.rs:127`), so waiting for the peer's CURRENT reply
    /// hands it an empty history while the first subscriber has the full set.
    ///
    /// THE DISCRIMINATOR is the untouched first subscriber. Replaying through
    /// the shared `tell` would satisfy every count below
    /// except that one — subscriber A would be told a second time about
    /// tokens it was told about live.
    #[cfg(feature = "keyexpr-wildcard-double")]
    #[test]
    fn a_second_history_subscriber_is_replayed_the_tokens_already_known() {
        let mut reg = LivelinessSubscriberRegistry::new();
        let first: Arc<Mutex<Vec<_>>> = Arc::new(Mutex::new(Vec::new()));
        reg.register(1, "liveliness/**", false, make_subscriber(first.clone()))
            .unwrap();
        // Ids deliberately out of ascending order: the replay is id-ordered.
        for (id, ke) in [
            (7u64, "liveliness/a"),
            (3, "liveliness/b"),
            (9, "liveliness/c"),
        ] {
            reg.dispatch_declare(
                &DeclareOwnedVariant::CodecZenohDeclToken(decl_token(id, 0, Some(ke))),
                &HashMap::new(),
            );
        }
        assert_eq!(first.lock().unwrap().len(), 3, "live arrivals fired A");

        let second: Arc<Mutex<Vec<_>>> = Arc::new(Mutex::new(Vec::new()));
        reg.register(2, "liveliness/**", true, make_subscriber(second.clone()))
            .unwrap();

        let replayed = second.lock().unwrap().clone();
        assert_eq!(
            replayed,
            vec![
                (LivelinessSampleKind::Put, "liveliness/b".to_string(), 3),
                (LivelinessSampleKind::Put, "liveliness/a".to_string(), 7),
                (LivelinessSampleKind::Put, "liveliness/c".to_string(), 9),
            ],
            "a history subscriber is owed every already-known token as a Put, \
             id-ordered",
        );
        assert_eq!(
            first.lock().unwrap().len(),
            3,
            "the replay is owed to the DECLARING slot only -- subscriber A was \
             already told about these tokens when they arrived live",
        );
    }

    /// R2359 — the wire-side twin of the replay gate below, and the half wz
    /// did not have. A token that ANSWERS a CURRENT interest is HISTORICAL,
    /// and upstream withholds it from every subscriber that did not ask for
    /// history: `zenoh/src/api/session.rs` @ `&& (!historical || sub.history)`.
    ///
    /// The scenario is the only one in which the two can be told apart on a
    /// single session: B declares future-only, then A declares with history,
    /// and A's CURRENT replay drags the peer's PRE-EXISTING tokens in. Without
    /// the gate B is told those tokens came alive now — the one event B
    /// declined by passing `history = false`.
    ///
    /// Driven through [`dispatch_messages`](LivelinessSubscriberRegistry::dispatch_messages)
    /// rather than the fan, because the claim is about a value DERIVED from the
    /// envelope: a test that passed `historical` by hand would pass with the
    /// derivation deleted.
    #[cfg(feature = "keyexpr-wildcard-double")]
    #[test]
    fn a_historical_token_is_withheld_from_a_future_only_subscriber() {
        let mut reg = LivelinessSubscriberRegistry::new();
        let future_only: Arc<Mutex<Vec<_>>> = Arc::new(Mutex::new(Vec::new()));
        let with_history: Arc<Mutex<Vec<_>>> = Arc::new(Mutex::new(Vec::new()));
        reg.register(
            1,
            "liveliness/**",
            false,
            make_subscriber(future_only.clone()),
        )
        .unwrap();
        reg.register(
            2,
            "liveliness/**",
            true,
            make_subscriber(with_history.clone()),
        )
        .unwrap();

        // interest_id = Some -> this Declare answers subscriber 2's CURRENT
        // interest. Both slots MATCH the keyexpr; only the history flag differs.
        reg.dispatch_messages(
            &[NetworkMessage::Declare(Box::new(
                declare_envelope_with_interest(
                    DeclareOwnedVariant::CodecZenohDeclToken(decl_token(
                        7,
                        0,
                        Some("liveliness/a"),
                    )),
                    Some(11),
                ),
            ))],
            &HashMap::new(),
        );

        assert_eq!(
            with_history.lock().unwrap().len(),
            1,
            "the subscriber that ASKED for history is owed the historical token",
        );
        assert!(
            future_only.lock().unwrap().is_empty(),
            "a future-only subscriber must not be told a pre-existing token \
             came alive just because a SIBLING subscriber asked for history",
        );
        assert_eq!(
            reg.peer_token_count(),
            1,
            "the gate is on DELIVERY, not on the table -- upstream inserts into \
             `remote_tokens` before the callback fan and so does this",
        );
    }

    /// THE CONTROL for the test above, and the reason its emptiness is a
    /// reading rather than an accident. The SAME two slots and the SAME token,
    /// differing only in the envelope's `interest_id`: unsolicited, so both
    /// subscribers are owed it. Without this, "B saw nothing" is equally
    /// explained by the pattern not matching or by B's sink being broken.
    #[test]
    fn an_unsolicited_token_reaches_a_future_only_subscriber_too() {
        let mut reg = LivelinessSubscriberRegistry::new();
        let future_only: Arc<Mutex<Vec<_>>> = Arc::new(Mutex::new(Vec::new()));
        let with_history: Arc<Mutex<Vec<_>>> = Arc::new(Mutex::new(Vec::new()));
        reg.register(
            1,
            "liveliness/a",
            false,
            make_subscriber(future_only.clone()),
        )
        .unwrap();
        reg.register(
            2,
            "liveliness/a",
            true,
            make_subscriber(with_history.clone()),
        )
        .unwrap();

        reg.dispatch_messages(
            &[NetworkMessage::Declare(Box::new(
                declare_envelope_with_interest(
                    DeclareOwnedVariant::CodecZenohDeclToken(decl_token(
                        7,
                        0,
                        Some("liveliness/a"),
                    )),
                    None,
                ),
            ))],
            &HashMap::new(),
        );

        assert_eq!(
            future_only.lock().unwrap().len(),
            1,
            "a LIVE arrival is exactly what `history = false` subscribes to",
        );
        assert_eq!(
            with_history.lock().unwrap().len(),
            1,
            "and the other slot too"
        );
    }

    /// A peer that meets this session after a subscriber is declared sends the tokens it holds
    /// as declarations of the initial interest, which no subscriber asked: each is news to a
    /// subscriber with no history, as its later retraction is, so the subscriber is told the
    /// token's whole life. Turned red by reading any envelope `interest_id` as an answer to a
    /// CURRENT interest, which withholds the `Put` and still tells the `Delete`.
    #[test]
    fn a_peers_initial_declarations_reach_a_future_only_subscriber() {
        let mut reg = LivelinessSubscriberRegistry::new();
        let future_only: Arc<Mutex<Vec<_>>> = Arc::new(Mutex::new(Vec::new()));
        reg.register(
            1,
            "liveliness/a",
            false,
            make_subscriber(future_only.clone()),
        )
        .unwrap();

        for (body, interest_id) in [
            (
                DeclareOwnedVariant::CodecZenohDeclToken(decl_token(7, 0, Some("liveliness/a"))),
                Some(crate::extbound::INITIAL_INTEREST_ID),
            ),
            (
                DeclareOwnedVariant::CodecZenohUndeclToken(undecl_token(7)),
                None,
            ),
        ] {
            reg.dispatch_messages(
                &[NetworkMessage::Declare(Box::new(
                    declare_envelope_with_interest(body, interest_id),
                ))],
                &HashMap::new(),
            );
        }

        let kinds: Vec<LivelinessSampleKind> = future_only
            .lock()
            .unwrap()
            .iter()
            .map(|(kind, ..)| *kind)
            .collect();
        assert_eq!(
            kinds,
            [LivelinessSampleKind::Put, LivelinessSampleKind::Delete],
            "the token's Put and its Delete both reach the subscriber"
        );
    }

    /// The retraction half. zenoh passes the same derived flag to its
    /// `UndeclareToken` arm — `zenoh/src/api/session.rs` @ `let interest_current = msg.interest_id.is_some();`
    /// — so a historical Delete is withheld from a future-only subscriber for
    /// the same reason its Put was: that subscriber was never told the token
    /// existed, and a Delete for a token it never saw is a phantom retraction.
    #[cfg(feature = "keyexpr-wildcard-double")]
    #[test]
    fn a_historical_undeclaration_is_withheld_from_a_future_only_subscriber() {
        let mut reg = LivelinessSubscriberRegistry::new();
        let future_only: Arc<Mutex<Vec<_>>> = Arc::new(Mutex::new(Vec::new()));
        let with_history: Arc<Mutex<Vec<_>>> = Arc::new(Mutex::new(Vec::new()));
        reg.register(
            1,
            "liveliness/**",
            false,
            make_subscriber(future_only.clone()),
        )
        .unwrap();
        reg.register(
            2,
            "liveliness/**",
            true,
            make_subscriber(with_history.clone()),
        )
        .unwrap();

        // Establish the token historically, then retract it historically.
        for body in [
            DeclareOwnedVariant::CodecZenohDeclToken(decl_token(7, 0, Some("liveliness/a"))),
            DeclareOwnedVariant::CodecZenohUndeclToken(undecl_token(7)),
        ] {
            reg.dispatch_messages(
                &[NetworkMessage::Declare(Box::new(
                    declare_envelope_with_interest(body, Some(11)),
                ))],
                &HashMap::new(),
            );
        }

        assert_eq!(
            with_history
                .lock()
                .unwrap()
                .iter()
                .filter(|(k, ..)| *k == LivelinessSampleKind::Delete)
                .count(),
            1,
            "the history subscriber saw the token, so it is owed the retraction",
        );
        assert!(
            future_only.lock().unwrap().is_empty(),
            "neither half of a historical token's life reaches a future-only \
             subscriber -- no Put, and therefore no Delete either",
        );
    }

    /// The `history` flag is what gates the replay, exactly as it gates the
    /// CURRENT bit on the wire (pico `net/liveliness.c:196`, zenoh's
    /// `if history { .. } else { vec![] }` at `api/session.rs:1768-1777`). A
    /// future-only subscriber asked for no snapshot and must be given none.
    #[test]
    fn a_non_history_subscriber_is_replayed_nothing() {
        let mut reg = LivelinessSubscriberRegistry::new();
        reg.dispatch_declare(
            &DeclareOwnedVariant::CodecZenohDeclToken(decl_token(7, 0, Some("liveliness/a"))),
            &HashMap::new(),
        );

        let sink: Arc<Mutex<Vec<_>>> = Arc::new(Mutex::new(Vec::new()));
        reg.register(1, "liveliness/**", false, make_subscriber(sink.clone()))
            .unwrap();

        assert_eq!(
            sink.lock().unwrap().len(),
            0,
            "future-only asked for no snapshot; replaying anyway would deliver \
             a Put for a token that arrived before the subscriber existed",
        );
    }

    /// The replay is keyexpr-matched by the DECLARING subscriber's own
    /// pattern, the same intersection both upstreams filter on
    /// (`key_expr.intersects(token)` / `_z_keyexpr_intersects`) — a known
    /// token outside the pattern is not owed to it.
    #[test]
    fn the_replay_is_filtered_by_the_declaring_subscribers_pattern() {
        let mut reg = LivelinessSubscriberRegistry::new();
        for (id, ke) in [(7u64, "liveliness/a"), (8, "other/b")] {
            reg.dispatch_declare(
                &DeclareOwnedVariant::CodecZenohDeclToken(decl_token(id, 0, Some(ke))),
                &HashMap::new(),
            );
        }
        assert_eq!(reg.peer_token_count(), 2);

        let sink: Arc<Mutex<Vec<_>>> = Arc::new(Mutex::new(Vec::new()));
        reg.register(1, "liveliness/a", true, make_subscriber(sink.clone()))
            .unwrap();

        let replayed = sink.lock().unwrap().clone();
        assert_eq!(
            replayed,
            vec![(LivelinessSampleKind::Put, "liveliness/a".to_string(), 7)],
            "only the tokens the subscriber's pattern matches are replayed",
        );
    }

    /// A subscriber registered without its replay is handed nothing at its registration, and the
    /// tokens it is owed are read one at a time, in ascending id, each found after the one before
    /// it: what an engine that calls its callbacks with no lock held walks, so no token it is owed
    /// is left out however many there are.
    #[cfg(feature = "keyexpr-wildcard-single")]
    #[test]
    fn an_unreplayed_subscribers_tokens_are_read_one_at_a_time() {
        let mut reg = LivelinessSubscriberRegistry::new();
        for (id, ke) in [(9u64, "liveliness/c"), (7, "liveliness/a"), (8, "other/b")] {
            reg.dispatch_declare(
                &DeclareOwnedVariant::CodecZenohDeclToken(decl_token(id, 0, Some(ke))),
                &HashMap::new(),
            );
        }
        let sink: Arc<Mutex<Vec<_>>> = Arc::new(Mutex::new(Vec::new()));
        assert!(reg
            .register_unreplayed(1, "liveliness/*", true, make_subscriber(sink.clone()))
            .unwrap());
        assert!(
            sink.lock().unwrap().is_empty(),
            "nothing is handed at the registration"
        );
        let mut walked = Vec::new();
        let mut after = None;
        while let Some(token) = reg.next_known_token(1, after) {
            walked.push((token.id, token.key.to_string()));
            after = Some(token.id);
        }
        assert_eq!(
            walked,
            [
                (7, "liveliness/a".to_string()),
                (9, "liveliness/c".to_string())
            ]
        );
        assert!(
            reg.next_known_token(2, None).is_none(),
            "CONTROL: an id no subscriber holds is owed nothing"
        );
    }

    /// R311y790 + R311y769 COMPOSE: after the local replay, the peer's own
    /// CURRENT reply for the same token id fires nothing, because
    /// `dispatch_declare` drops a `DeclToken` whose id the table already
    /// holds (first-declaration-wins, zenoh's `Entry::Vacant` arm at
    /// `api/session.rs:2633`). Without that guard the replay would DOUBLE the
    /// history it exists to supply, which is why this pin lives beside it.
    #[test]
    fn the_replay_and_the_peers_current_reply_do_not_double_fire() {
        let mut reg = LivelinessSubscriberRegistry::new();
        reg.dispatch_declare(
            &DeclareOwnedVariant::CodecZenohDeclToken(decl_token(7, 0, Some("liveliness/a"))),
            &HashMap::new(),
        );

        let sink: Arc<Mutex<Vec<_>>> = Arc::new(Mutex::new(Vec::new()));
        reg.register(1, "liveliness/a", true, make_subscriber(sink.clone()))
            .unwrap();
        assert_eq!(sink.lock().unwrap().len(), 1, "replayed once at declare");

        // The peer answers the CURRENT interest with the token it already
        // declared before this subscriber existed.
        reg.dispatch_declare(
            &DeclareOwnedVariant::CodecZenohDeclToken(decl_token(7, 0, Some("liveliness/a"))),
            &HashMap::new(),
        );
        assert_eq!(
            sink.lock().unwrap().len(),
            1,
            "the peer's CURRENT reply for an already-known id must not fire a \
             second Put on top of the replay",
        );
    }

    /// R311y521 — link loss fires a Delete for EVERY remote token and empties
    /// the table, as pico's `_z_liveliness_subscription_undeclare_all` does.
    ///
    /// The keyexprs are asserted by NAME, not just counted: a flush that fired
    /// the right number of Deletes with a wrong or empty keyexpr would tell a
    /// subscriber the wrong token died.
    #[test]
    fn link_loss_flushes_every_remote_token_as_a_delete() {
        let mut reg = LivelinessSubscriberRegistry::new();
        let sink: Arc<Mutex<Vec<_>>> = Arc::new(Mutex::new(Vec::new()));
        // One subscriber on each token's key, all into one sink: each Delete reaches exactly the
        // subscriber of its own key, so the sink reads the order the flush fires in.
        for (subscriber, ke) in [
            (1u64, "liveliness/a"),
            (2, "liveliness/b"),
            (3, "liveliness/c"),
        ] {
            reg.register(subscriber, ke, false, make_subscriber(sink.clone()))
                .unwrap();
        }
        for (id, ke) in [
            (7u64, "liveliness/a"),
            (3, "liveliness/b"),
            (9, "liveliness/c"),
        ] {
            reg.dispatch_declare(
                &DeclareOwnedVariant::CodecZenohDeclToken(decl_token(id, 0, Some(ke))),
                &HashMap::new(),
            );
        }
        assert_eq!(reg.peer_token_count(), 3);
        sink.lock().unwrap().clear();

        assert_eq!(reg.flush_peer_tokens_on_link_loss(), 3);

        let captured = sink.lock().unwrap().clone();
        assert_eq!(captured.len(), 3, "one Delete per remote token");
        assert!(
            captured.iter().all(|c| c.0 == LivelinessSampleKind::Delete),
            "link loss produces Deletes, never Puts: {captured:?}"
        );
        // Ordered by token id, which is this impl's determinism choice.
        assert_eq!(
            captured.iter().map(|c| c.1.as_str()).collect::<Vec<_>>(),
            vec!["liveliness/b", "liveliness/a", "liveliness/c"],
            "each Delete must name the token that actually died"
        );
        assert_eq!(
            reg.peer_token_count(),
            0,
            "the table is emptied, so a re-declare after reopen is a fresh Put \
             rather than a second one for a token the app was never told died"
        );
    }

    /// A link loss retracted while `room` allows stops where it says no: the
    /// tokens left stay in the table, and a later call retracts them in the
    /// same order, so no Delete is lost to a caller that had no room for it.
    #[cfg(feature = "keyexpr-wildcard-double")]
    #[test]
    fn link_loss_flushed_while_there_is_room_leaves_the_rest_for_later() {
        let mut reg = LivelinessSubscriberRegistry::new();
        let sink: Arc<Mutex<Vec<_>>> = Arc::new(Mutex::new(Vec::new()));
        reg.register(1, "liveliness/**", false, make_subscriber(sink.clone()))
            .unwrap();
        for (id, ke) in [
            (7u64, "liveliness/a"),
            (3, "liveliness/b"),
            (9, "liveliness/c"),
        ] {
            reg.dispatch_declare(
                &DeclareOwnedVariant::CodecZenohDeclToken(decl_token(id, 0, Some(ke))),
                &HashMap::new(),
            );
        }
        sink.lock().unwrap().clear();
        let mut allowed = 1usize;
        let mut once = || {
            let fits = allowed > 0;
            allowed = allowed.saturating_sub(1);
            fits
        };
        assert_eq!(
            reg.table.flush_peer_tokens_on_link_loss_while(
                crate::table_view::TableViewMut::new(reg.peer.kind_mut(), &reg.keys),
                &mut once
            ),
            (1, false),
            "one Delete had room, the rest wait"
        );
        assert_eq!(reg.peer_token_count(), 2, "the rest stay in the table");
        assert_eq!(
            reg.table.flush_peer_tokens_on_link_loss_while(
                crate::table_view::TableViewMut::new(reg.peer.kind_mut(), &reg.keys),
                &mut || true
            ),
            (2, true)
        );
        let names: Vec<String> = sink.lock().unwrap().iter().map(|c| c.1.clone()).collect();
        assert_eq!(
            names,
            ["liveliness/b", "liveliness/a", "liveliness/c"],
            "the same order as one flush"
        );
        assert_eq!(reg.peer_token_count(), 0);
    }

    /// The negative arm: a flush with nothing registered is a no-op that fires
    /// no sample. Without it, "3 Deletes" above could be satisfied by a flush
    /// that fabricates one per SLOT rather than per TOKEN.
    #[test]
    fn link_loss_with_no_remote_tokens_fires_nothing() {
        let mut reg = LivelinessSubscriberRegistry::new();
        let sink: Arc<Mutex<Vec<_>>> = Arc::new(Mutex::new(Vec::new()));
        reg.register(1, "liveliness/**", false, make_subscriber(sink.clone()))
            .unwrap();
        assert_eq!(reg.flush_peer_tokens_on_link_loss(), 0);
        assert!(sink.lock().unwrap().is_empty());
    }

    /// A token the subscriber's pattern does NOT match is still flushed from
    /// the table, but fires no sample — the same asymmetry `dispatch_declare`
    /// already has, kept explicit so a future "fan to every slot" shortcut
    /// cannot pass silently.
    #[test]
    fn link_loss_flushes_an_unmatched_token_without_firing_it() {
        let mut reg = LivelinessSubscriberRegistry::new();
        let sink: Arc<Mutex<Vec<_>>> = Arc::new(Mutex::new(Vec::new()));
        reg.register(1, "liveliness/**", false, make_subscriber(sink.clone()))
            .unwrap();
        reg.dispatch_declare(
            &DeclareOwnedVariant::CodecZenohDeclToken(decl_token(4, 0, Some("other/thing"))),
            &HashMap::new(),
        );
        sink.lock().unwrap().clear();

        assert_eq!(reg.flush_peer_tokens_on_link_loss(), 1);
        assert!(sink.lock().unwrap().is_empty());
        assert_eq!(reg.peer_token_count(), 0);
    }

    /// A token on a key the session's closed key set does not meet is not held, not missed and told
    /// to no one, and leaves the token its id named; one an advanced entity declares beside a key
    /// of the set is held. The CONTROL is the same token under an open gate. Turned red by a token
    /// taken without asking the set (`RemoteTokens::read_token`), or one outside it read as missed.
    #[cfg(all(feature = "storage-profile", feature = "key-set-closed"))]
    #[test]
    fn a_token_outside_the_closed_set_is_neither_held_nor_missed() {
        use crate::key_gate::{DeclaredKeys, KeyGate};
        let keys = crate::bounded::InlineKeys;
        let mut decls: RemoteDeclPeer = RemoteDeclPeer::default();
        let peer: &mut RemoteTokens = decls.kind_mut();
        let closed = KeyGate::closed(&crate::key_catalogue::tests::TABLE).declared_keys();
        let theirs: HashMap<u64, String> = HashMap::new();
        for (id, key, declared, news) in [
            (1, "b/x", closed, false),
            (2, "a/b", closed, true),
            (2, "b/x", closed, false),
            (3, "a/b/@adv/sub/2e/7/_", closed, true),
            (4, "b/x", DeclaredKeys::EVERY, true),
        ] {
            let spaces: MappingSpaces<'_, crate::bounded::Heap> = (&theirs).into();
            assert_eq!(
                peer.take_token(
                    crate::table_view::SetLent::new(&keys, FaceLink::UNNAMED),
                    &DeclareOwnedVariant::CodecZenohDeclToken(decl_token(id, 0, Some(key))),
                    spaces.of_declarations(declared),
                    false,
                    &mut TokenNews::default()
                ),
                news,
                "{id} on {key}"
            );
        }
        assert_eq!(peer.count(&keys), 3, "2, 3 and the CONTROL");
        assert!(!peer.misses());
    }

    /// A token taken for a caller that hands it out itself is bound as the fan binds it and its
    /// news written: a `Put` under its key, historical as its envelope says; a repeat writes
    /// none; its retraction a `Delete` under the key the table held; a lost link's tokens one
    /// `Delete` each, lowest id first and never historical, then none. The CONTROL is a
    /// retraction of an id never held that names no key, which writes no news. Turned red by news
    /// that names another key or id than the fan would tell, or a take that leaves the table as
    /// the fan would not.
    #[cfg(feature = "storage-profile")]
    #[test]
    fn a_token_taken_for_its_caller_writes_what_the_rows_are_told() {
        let keys = crate::bounded::InlineKeys;
        let mut decls: RemoteDeclPeer = RemoteDeclPeer::default();
        let peer: &mut RemoteTokens = decls.kind_mut();
        let mut news = TokenNews::default();
        let told = |news: &TokenNews| {
            let sample = news.sample();
            (
                sample.kind,
                sample.keyexpr.to_string(),
                sample.token_id,
                news.historical(),
            )
        };
        let declare = |id: u64, key: &str| {
            DeclareOwnedVariant::CodecZenohDeclToken(decl_token(id, 0, Some(key)))
        };
        assert!(peer.take_token(
            crate::table_view::SetLent::new(&keys, FaceLink::UNNAMED),
            &declare(7, "t/a"),
            &HashMap::new(),
            true,
            &mut news
        ));
        assert_eq!(
            told(&news),
            (LivelinessSampleKind::Put, "t/a".to_string(), 7, true)
        );
        assert!(
            !peer.take_token(
                crate::table_view::SetLent::new(&keys, FaceLink::UNNAMED),
                &declare(7, "t/other"),
                &HashMap::new(),
                false,
                &mut news
            ),
            "a repeat writes no news"
        );
        assert!(
            !peer.take_token(
                crate::table_view::SetLent::new(&keys, FaceLink::UNNAMED),
                &DeclareOwnedVariant::CodecZenohUndeclToken(undecl_token(9)),
                &HashMap::new(),
                false,
                &mut news
            ),
            "CONTROL: a retraction of an id never held, naming no key, writes none"
        );
        assert!(peer.take_token(
            crate::table_view::SetLent::new(&keys, FaceLink::UNNAMED),
            &DeclareOwnedVariant::CodecZenohUndeclToken(undecl_token(7)),
            &HashMap::new(),
            false,
            &mut news
        ));
        assert_eq!(
            told(&news),
            (LivelinessSampleKind::Delete, "t/a".to_string(), 7, false)
        );
        assert_eq!(peer.count(&keys,), 0, "the retraction unbound it");
        for (id, key) in [(4, "t/four"), (2, "t/two")] {
            assert!(peer.take_token(
                crate::table_view::SetLent::new(&keys, FaceLink::UNNAMED),
                &declare(id, key),
                &HashMap::new(),
                false,
                &mut news
            ));
        }
        assert!(peer.take_lost(
            crate::table_view::SetLent::new(&keys, FaceLink::UNNAMED),
            &mut news
        ));
        assert_eq!(
            told(&news),
            (LivelinessSampleKind::Delete, "t/two".to_string(), 2, false)
        );
        assert!(peer.take_lost(
            crate::table_view::SetLent::new(&keys, FaceLink::UNNAMED),
            &mut news
        ));
        assert_eq!(
            told(&news),
            (LivelinessSampleKind::Delete, "t/four".to_string(), 4, false)
        );
        assert!(
            !peer.take_lost(
                crate::table_view::SetLent::new(&keys, FaceLink::UNNAMED),
                &mut news
            ),
            "none left"
        );
        assert_eq!(peer.count(&keys,), 0);
    }

    /// The end of a peer's answer takes each token it did not say again, the lowest id first, its
    /// `Delete` that of a retraction, and none it said, declared since, or had taken back over
    /// another link. CONTROL: a token said again is no news. Turned red by a repeat that leaves its
    /// row marked (`RemoteTokens::told_declared`), or by a sweep of the tokens taken back.
    #[cfg(feature = "storage-profile")]
    #[test]
    fn the_end_of_an_answer_takes_the_tokens_not_said_again() {
        const NAMES: [&str; 6] = ["", "t/1", "t/2", "t/3", "t/4", "t/5"];
        let keys = crate::bounded::InlineKeys;
        let lent = || crate::table_view::SetLent::new(&keys, FaceLink::UNNAMED);
        let mut decls: RemoteDeclPeer = RemoteDeclPeer::default();
        let mut news = TokenNews::default();
        let declare = |decls: &mut RemoteDeclPeer, news: &mut TokenNews, id: u64| {
            let peer: &mut RemoteTokens = decls.kind_mut();
            peer.take_token(
                lent(),
                &DeclareOwnedVariant::CodecZenohDeclToken(decl_token(
                    id,
                    0,
                    Some(NAMES[id as usize]),
                )),
                &HashMap::new(),
                false,
                news,
            )
        };
        for id in 1..=4 {
            assert!(declare(&mut decls, &mut news, id), "{id}");
        }
        let mut peer = crate::table_view::TableViewMut::from_set(&mut decls, lent());
        peer.mark_unheard(crate::declare::remote::AsksKey::new(&mut |_, _| true));
        let mut tokens = peer.into_tokens();
        assert!(tokens.take_back(4, NAMES[4]), "CONTROL: it stood");
        assert!(!declare(&mut decls, &mut news, 2), "CONTROL: said again");
        assert!(declare(&mut decls, &mut news, 5));
        let mut tokens =
            crate::table_view::TableViewMut::from_set(&mut decls, lent()).into_tokens();
        for (after, gone) in [(None, 1), (Some(1), 3)] {
            assert!(tokens.take_unheard(&mut news, after));
            let sample = news.sample();
            assert_eq!(
                (sample.kind, sample.keyexpr, sample.token_id),
                (LivelinessSampleKind::Delete, NAMES[gone as usize], gone)
            );
        }
        assert!(!tokens.take_unheard(&mut news, Some(3)));
        assert_eq!(tokens.shared().count(), 3, "2, 4 taken back, and 5");
    }

    /// A token told gone with its member keeps its row, which reaches none: told there again where the
    /// member goes on, the lowest first, news where the member says it again, and let go of for a token
    /// the rows have no room for. The CONTROLs are a second
    /// retraction, which tells nothing, and another member's ask. Turned red by a retraction that
    /// lets go of the row (`RemoteTokens::turned`), by one said again read as a repeat
    /// (`RemoteTokens::told_declared`), or by a row kept against a token that is there
    /// (`RemoteDeclPeer::makes_room`).
    #[cfg(all(feature = "session-multicast", feature = "storage-profile"))]
    #[test]
    fn a_token_gone_with_its_member_is_there_again_where_that_one_goes_on() {
        use crate::limit_binding::Quota;
        use crate::wire_id::{sender_entity_id, EntityId};
        use LivelinessSampleKind::{Delete, Put};
        const NAMES: [&str; 4] = ["", "t/1", "t/2", "t/3"];
        let mut limits = crate::limits::SessionLimits::defaults();
        if limits.select_max_remote_decls(Quota::at_most(2)).is_err() {
            // A build whose domain is one value states no lower quota.
            return;
        }
        let mut peers = crate::peer_tables::PeerTables::<crate::bounded::Static>::boxed_static();
        let aliases: HashMap<u64, String> = HashMap::new();
        let mut room = KeyexprRow::new_static();
        let mut tokens = peers.views_mut().remote.into_tokens();
        tokens.limit_to(limits.max_remote_decls_held());
        let mut news = TokenNews::default();
        let id = |nth: usize| sender_entity_id(1, nth as u64);
        macro_rules! reads {
            ($declare:expr) => {{
                let owned = $declare;
                let wire = owned.try_as_borrowed().expect("a view").encode_to_vec();
                let declare = wz_codecs::declare::DeclareView::decode(
                    &mut sce_forge_runtime::codec::SceCursor::new(&wire),
                )
                .expect("it decodes");
                tokens.take_token_view(
                    &declare.body,
                    &aliases,
                    false,
                    (&mut room).into(),
                    &mut news,
                )
            }};
        }
        macro_rules! declares {
            ($nth:expr) => {
                reads!(declare_envelope_decl_token(decl_token(
                    id($nth),
                    0,
                    Some(NAMES[$nth])
                )))
            };
        }
        macro_rules! goes {
            ($nth:expr) => {
                tokens.take_turned((1, false), &mut news, Some(id($nth - 1)))
            };
        }
        macro_rules! there {
            ($member:expr, $after:expr) => {
                tokens.take_turned(($member, true), &mut news, $after)
            };
        }
        let told = |news: &TokenNews, kind, nth: usize| {
            let sample = news.sample();
            (sample.kind, sample.keyexpr, sample.token_id) == (kind, NAMES[nth], id(nth))
        };
        assert_eq!(declares!(1), DeclareCame::MOVED);
        assert_eq!(declares!(2), DeclareCame::MOVED);
        for nth in [2, 1] {
            assert_eq!(goes!(nth), Some((id(nth), true)), "{nth}");
            assert!(told(&news, Delete, nth), "{nth}");
            assert!(!tokens.shared().holds(id(nth), NAMES[nth], EntityId::MAX));
        }
        assert_eq!(goes!(1), None, "CONTROL: told once");
        assert_eq!(there!(2, None), None, "CONTROL: another's");
        for nth in [1, 2] {
            let after = Some(id(nth - 1));
            let taken = there!(1, after);
            assert_eq!(taken, Some((id(nth), true)), "{nth}");
            assert!(told(&news, Put, nth), "the lowest first: {nth}");
            assert!(tokens.shared().holds(id(nth), NAMES[nth], EntityId::MAX));
        }
        assert_eq!(there!(1, None), None, "each once");
        assert_eq!(declares!(1), DeclareCame::NOTHING, "it was told there");

        assert_eq!(goes!(1), Some((id(1), true)));
        assert_eq!(declares!(1), DeclareCame::MOVED, "said again");
        assert!(told(&news, Put, 1));

        assert_eq!(goes!(2), Some((id(2), true)));
        let in_its_row = DeclareCame::MOVED | DeclareCame::IN_PLACE_OF_A_TOKEN;
        assert_eq!(declares!(3), in_its_row, "in the row of the second");
        assert!(in_its_row.lost_a_row() && !DeclareCame::MOVED.lost_a_row());
        assert_eq!(there!(1, None), None, "which went");

        assert_eq!(goes!(1), Some((id(1), true)));
        assert!(tokens.shared().holds_let_go(1), "CONTROL: its row stands");
    }

    /// A token the node of a group says again in the life it goes on in is that token, by an id and by its key
    /// alone: it is news to those alone that came since the doubt, and is of the life before no more. The
    /// CONTROL is another node's on the key, which is news to every one. Turned red by one said under a `0` read as another
    /// (`RemoteTokens::told_declared`).
    #[cfg(all(
        feature = "session-multicast",
        feature = "codec-frame",
        feature = "codec-join",
        feature = "codec-close",
        feature = "storage-profile"
    ))]
    #[test]
    fn a_token_a_node_says_again_past_a_doubt_is_no_news_by_its_key_either() {
        use crate::multicast_member_scope::MemberRows;
        use crate::wire_id::sender_entity_id;
        let aliases: HashMap<u64, String> = HashMap::new();
        let every = super::super::remote::Audience::EVERY;
        let since = super::super::remote::Audience::since(0);
        for id in [4, 0] {
            let mut peers =
                crate::peer_tables::PeerTables::<crate::bounded::Static>::boxed_static();
            let mut room = KeyexprRow::new_static();
            let mut news = TokenNews::default();
            let mut says = |peers: &mut crate::peer_tables::PeerTables<_>, member: u64| {
                let id = sender_entity_id(member, id);
                let owned = declare_envelope_decl_token(decl_token(id, 0, Some("t/1")));
                let wire = owned.try_as_borrowed().expect("a view").encode_to_vec();
                let declare = wz_codecs::declare::DeclareView::decode(
                    &mut sce_forge_runtime::codec::SceCursor::new(&wire),
                )
                .expect("it decodes");
                let came = peers.views_mut().remote.into_tokens().take_token_view(
                    &declare.body,
                    &aliases,
                    false,
                    (&mut room).into(),
                    &mut news,
                );
                (came, news.to)
            };
            assert_eq!(says(&mut peers, 1), (DeclareCame::MOVED, every), "{id}");
            peers.views_mut().remote.mark_member(
                1,
                crate::member_duty::Duty::DoubtLife,
                0,
                crate::declare::remote::AsksKey::new(&mut |_, _| false),
            );
            let former = |peers: &crate::peer_tables::PeerTables<_>| {
                MemberRows::former_of(1).next_in(peers).is_some()
            };
            assert!(former(&peers), "CONTROL: of the life before, {id}");
            assert_eq!(says(&mut peers, 1), (DeclareCame::MOVED, since), "{id}");
            assert!(!former(&peers), "{id}");
            assert_eq!(
                peers.views_mut().remote.into_tokens().shared().count(),
                1,
                "{id}"
            );
            let another = says(&mut peers, 2);
            assert_eq!(another, (DeclareCame::MOVED, every), "CONTROL: {id}");
        }
    }

    /// A token the life before its node's may have said stands beside those of the life the node is in: a new
    /// one is told to every one and ends as that life does, under no name its node says by, and one that
    /// stands is as sure as it was and is no news, one told gone but told there. As the node says it in the
    /// life it is in, it is news to those alone that came since. The CONTROLs are what
    /// the node says by the id the former token came by, and its end by it. Turned red by such a
    /// token held as one of the life the node is in (`RemoteTokens::told_declared`) and by one that
    /// changes a line that stands (`RemoteTokens::held_former`).
    #[cfg(all(
        feature = "session-multicast",
        feature = "codec-frame",
        feature = "codec-join",
        feature = "codec-close",
        feature = "storage-profile"
    ))]
    #[test]
    fn a_token_the_life_before_may_have_said_ends_with_it_and_makes_none_unsure() {
        use crate::multicast_member_scope::MemberRows;
        use crate::wire_id::sender_entity_id;
        let aliases: HashMap<u64, String> = HashMap::new();
        let every = super::super::remote::Audience::EVERY;
        let mut peers = crate::peer_tables::PeerTables::<crate::bounded::Static>::boxed_static();
        let mut room = KeyexprRow::new_static();
        let mut news = TokenNews::default();
        let mut says = |peers: &mut crate::peer_tables::PeerTables<_>, id, key, former, given| {
            let owned =
                declare_envelope_decl_token(decl_token(sender_entity_id(1, id), 0, Some(key)));
            let wire = owned.try_as_borrowed().expect("a view").encode_to_vec();
            let declare = wz_codecs::declare::DeclareView::decode(
                &mut sce_forge_runtime::codec::SceCursor::new(&wire),
            )
            .expect("it decodes");
            news.said_before(former);
            news.read_after(given);
            let came = peers.views_mut().remote.into_tokens().take_token_view(
                &declare.body,
                &aliases,
                false,
                (&mut room).into(),
                &mut news,
            );
            (came.moved(), news.to)
        };
        let count = |peers: &mut crate::peer_tables::PeerTables<_>| {
            peers.views_mut().remote.into_tokens().shared().count()
        };
        let former = |peers: &crate::peer_tables::PeerTables<_>| {
            MemberRows::former_of(1).next_in(peers).is_some()
        };

        assert!(says(&mut peers, 4, "t/sure", false, 1).0);
        assert!(!says(&mut peers, 9, "t/sure", true, 2).0, "it stands");
        assert_eq!(count(&mut peers), 1, "in the one row it has");
        assert!(!former(&peers), "as sure as it was");

        assert_eq!(says(&mut peers, 4, "t/old", true, 3), (true, every));
        assert_eq!(count(&mut peers), 2);
        assert!(former(&peers), "of the life before");
        assert!(!says(&mut peers, 4, "t/old", true, 4).0, "a repeat");
        assert!(
            !says(&mut peers, 4, "t/sure", false, 4).0,
            "CONTROL: by its id"
        );

        let since = super::super::remote::Audience::since(3);
        assert_eq!(says(&mut peers, 5, "t/old", false, 5), (true, since));
        assert!(!former(&peers), "said in the life the node is in");
        assert_eq!(count(&mut peers), 2);

        let mut gone = TokenNews::default();
        let turns = |peers: &mut crate::peer_tables::PeerTables<_>, gone: &mut TokenNews| {
            let mut tokens = peers.views_mut().remote.into_tokens();
            tokens.take_turned((1, false), gone, None)
        };
        let told = turns(&mut peers, &mut gone);
        assert_eq!(told, Some((sender_entity_id(1, 4), true)), "CONTROL");
        assert_eq!(says(&mut peers, 9, "t/sure", true, 6), (true, every));
        assert!(!says(&mut peers, 9, "t/sure", true, 7).0, "told there once");
        assert_eq!(count(&mut peers), 2);
    }

    /// A token's row keeps the last entity id handed out as it was bound, and a walk of what a
    /// subscriber found standing reads no token bound after a later one; a repeat of the token keeps
    /// what its first declaration said, as it keeps its key. The CONTROL is the walk of every token.
    /// Turned red by a walk that reads a token whenever it was bound
    /// (`RemoteTokens::next_known_token`) and by a token bound with another id than its news is
    /// read after (`RemoteTokens::take_token`).
    #[cfg(feature = "storage-profile")]
    #[test]
    fn a_walk_of_the_tokens_that_stood_reads_none_bound_since() {
        let keys = crate::bounded::InlineKeys;
        let mut decls: RemoteDeclPeer = RemoteDeclPeer::default();
        let peer: &mut RemoteTokens = decls.kind_mut();
        let mut news = TokenNews::default();
        let mut take = |peer: &mut RemoteTokens, id: u64, key: &str, given| {
            news.read_after(given);
            peer.take_token(
                crate::table_view::SetLent::new(&keys, FaceLink::UNNAMED),
                &DeclareOwnedVariant::CodecZenohDeclToken(decl_token(id, 0, Some(key))),
                &HashMap::new(),
                false,
                &mut news,
            )
        };
        let since = 0x0001_0002;
        assert!(take(peer, 7, "t/a", since - 1));
        assert!(take(peer, 9, "t/b", since));
        assert!(!take(peer, 7, "t/a", since), "a repeat");
        let read = |key, given| {
            let token = peer.next_known_token(&keys, &AskedKey::new(key), given, None);
            token.map(|token| (token.id, token.key))
        };
        assert_eq!(read("t/a", since - 1), Some((7, "t/a")));
        assert_eq!(read("t/a", since - 2), None);
        assert_eq!(read("t/b", since - 1), None);
        assert_eq!(
            read("t/b", crate::wire_id::EntityId::MAX),
            Some((9, "t/b")),
            "CONTROL"
        );
    }

    /// A walk of many tokens in ascending id, a history's, that of a lost link's retractions, or of
    /// those an answer left unsaid among as many it said, reads each row a few times whatever ids the
    /// peer chose, and the highest one is read in its order all the same. A table whose rows are laid
    /// out in itself, no more than the build fixes, is read whole for each and only its order is held
    /// here. Turned red by a walk that starts at the least id again for each token it reads
    /// (`RemoteTokens::next_known_token`, `next_round`), by one that passes an id over, and by one that
    /// begins again past the highest id.
    #[cfg(feature = "storage-profile")]
    #[test]
    fn a_walk_of_many_tokens_reads_each_row_a_few_times() {
        const MANY: u64 = 400;
        let keys = crate::bounded::InlineKeys;
        let lent = || crate::table_view::SetLent::new(&keys, FaceLink::UNNAMED);
        let held = |ids: &[u64]| {
            let mut decls: RemoteDeclPeer = RemoteDeclPeer::default();
            let peer: &mut RemoteTokens = decls.kind_mut();
            // Declared out of the order they are read in.
            for &id in ids.iter().rev() {
                assert!(peer.take_token(
                    lent(),
                    &DeclareOwnedVariant::CodecZenohDeclToken(decl_token(id, 0, Some("t/a"))),
                    &HashMap::new(),
                    false,
                    &mut TokenNews::default(),
                ));
            }
            decls
        };
        let history = |ids: &[u64]| {
            let mut decls = held(ids);
            let peer: &mut RemoteTokens = decls.kind_mut();
            let (mut read, mut after) = (Vec::new(), None);
            let pattern = AskedKey::new("t/a");
            while let Some(token) =
                peer.next_known_token(&keys, &pattern, crate::wire_id::EntityId::MAX, after)
            {
                assert!(read.len() < ids.len(), "it ends: {read:?}");
                read.push(token.id);
                after = Some(token.id);
            }
            read
        };
        let lost = |ids: &[u64]| {
            let mut decls = held(ids);
            let peer: &mut RemoteTokens = decls.kind_mut();
            let mut read = Vec::new();
            let mut news = TokenNews::default();
            while peer.take_lost(lent(), &mut news) {
                read.push(news.sample().token_id);
            }
            read
        };
        // Every other one said again, and the rest taken.
        let unsaid = |ids: &[u64]| {
            let mut decls = held(ids);
            let mut peer = crate::table_view::TableViewMut::from_set(&mut decls, lent());
            peer.mark_unheard(crate::declare::remote::AsksKey::new(&mut |_, _| true));
            let mut news = TokenNews::default();
            for &id in ids.iter().step_by(2) {
                let tokens: &mut RemoteTokens = decls.kind_mut();
                assert!(!tokens.take_token(
                    lent(),
                    &DeclareOwnedVariant::CodecZenohDeclToken(decl_token(id, 0, Some("t/a"))),
                    &HashMap::new(),
                    false,
                    &mut news,
                ));
            }
            let mut tokens =
                crate::table_view::TableViewMut::from_set(&mut decls, lent()).into_tokens();
            crate::slot_map::finds::of(|| {
                let (mut read, mut after) = (Vec::new(), None);
                while tokens.take_unheard(&mut news, after) {
                    read.push(news.sample().token_id);
                    after = Some(news.sample().token_id);
                }
                read
            })
        };
        let tokens = {
            let mut decls: RemoteDeclPeer = RemoteDeclPeer::default();
            let peer: &mut RemoteTokens = decls.kind_mut();
            let taken = (1..=MANY).take_while(|&id| {
                peer.take_token(
                    lent(),
                    &DeclareOwnedVariant::CodecZenohDeclToken(decl_token(id, 0, Some("t/a"))),
                    &HashMap::new(),
                    false,
                    &mut TokenNews::default(),
                )
            });
            taken.count() as u64
        };
        assert!(
            tokens == MANY || tokens == caps::INLINE_REMOTE_DECLS as u64,
            "the table takes them all, or fills its rows: {tokens}"
        );
        // The farthest apart: each of another member of a group, under a number that is not 0.
        for apart in [1, 2, 100, (1 << 32) + 1] {
            let ids: Vec<u64> = (1..=tokens).map(|nth| nth * apart).collect();
            let few = if tokens == MANY {
                (tokens * 6 + 16 * 16) as usize
            } else {
                usize::MAX
            };
            let (reads, read) = crate::slot_map::finds::of(|| history(&ids));
            assert_eq!(read, ids);
            assert!(reads < few, "{apart} apart, a history: {reads}");
            let (reads, read) = crate::slot_map::finds::of(|| lost(&ids));
            assert_eq!(read, ids);
            assert!(reads < few, "{apart} apart, a lost link: {reads}");
            let (reads, read) = unsaid(&ids);
            assert!(read.iter().eq(ids.iter().skip(1).step_by(2)));
            assert!(reads < few, "{apart} apart, an answer: {reads}");
        }
        // Where a token declared under `0` is held under an id past the others, `0` is no row's id.
        let least = u64::from(cfg!(feature = "sourced-tokens"));
        let far = [least, 7, 9_000, u64::MAX - 1, u64::MAX];
        assert_eq!(history(&far), far);
        assert_eq!(lost(&far), far);
    }

    /// A walk asked with a key whose facts are read already finds a token on that key and reads neither
    /// text again. CONTROL: the same key asked with none is read once. Turned red by the walk asking
    /// with the key's text alone (`RemoteTokens::next_known_token`).
    #[cfg(feature = "storage-profile")]
    #[test]
    fn a_walk_asked_with_a_keys_facts_reads_no_key() {
        use crate::keyexpr_match::{keys_read, KeyFacts};
        let keys = crate::bounded::InlineKeys;
        let mut decls: RemoteDeclPeer = RemoteDeclPeer::default();
        let peer: &mut RemoteTokens = decls.kind_mut();
        assert!(peer.take_token(
            crate::table_view::SetLent::new(&keys, FaceLink::UNNAMED),
            &DeclareOwnedVariant::CodecZenohDeclToken(decl_token(7, 0, Some("t/a"))),
            &HashMap::new(),
            false,
            &mut TokenNews::default(),
        ));
        let read = |key| {
            let token = peer.next_known_token(&keys, &key, crate::wire_id::EntityId::MAX, None);
            token.map(|token| (token.id, token.key))
        };
        let known = AskedKey::known("t/a", KeyFacts::of("t/a"));
        let start = keys_read();
        assert_eq!(read(known), Some((7, "t/a")));
        assert_eq!(keys_read(), start);
        assert_eq!(read(AskedKey::new("t/a")), Some((7, "t/a")));
        assert_eq!(keys_read(), start + 1, "CONTROL");
    }

    /// A token's news is a `Put` for a declaration, and a `Delete` for a retraction of a token the
    /// table held, for one of an id it never held, told under the key it carries, and for a lost
    /// link's token. Turned red by the kind `told_undeclared` or `take_lost` writes.
    #[cfg(all(feature = "storage-profile", feature = "unheld-token-retraction"))]
    #[test]
    fn a_tokens_news_is_a_put_as_it_comes_and_a_delete_however_it_goes() {
        let keys = crate::bounded::InlineKeys;

        let mut decls: RemoteDeclPeer = RemoteDeclPeer::default();
        let peer: &mut RemoteTokens = decls.kind_mut();
        let mut news = TokenNews::default();
        let told = |news: &TokenNews| (news.sample().kind, news.sample().keyexpr.to_string());
        let declare = |id: u64, key: &str| {
            DeclareOwnedVariant::CodecZenohDeclToken(decl_token(id, 0, Some(key)))
        };
        assert!(peer.take_token(
            crate::table_view::SetLent::new(&keys, FaceLink::UNNAMED),
            &declare(7, "t/a"),
            &HashMap::new(),
            false,
            &mut news
        ));
        assert_eq!(
            told(&news),
            (LivelinessSampleKind::Put, "t/a".to_string()),
            "a declaration"
        );
        assert!(peer.take_token(
            crate::table_view::SetLent::new(&keys, FaceLink::UNNAMED),
            &DeclareOwnedVariant::CodecZenohUndeclToken(undecl_token(7)),
            &HashMap::new(),
            false,
            &mut news
        ));
        assert_eq!(
            told(&news),
            (LivelinessSampleKind::Delete, "t/a".to_string())
        );
        let unheld = fx::stamped(fx::declare(fx::undecl_token_naming(0, 0, "t/b"))).body;
        assert!(peer.take_token(
            crate::table_view::SetLent::new(&keys, FaceLink::UNNAMED),
            &unheld,
            &HashMap::new(),
            false,
            &mut news
        ));
        assert_eq!(
            told(&news),
            (LivelinessSampleKind::Delete, "t/b".to_string()),
            "a retraction of a token no table held"
        );
        assert!(peer.take_token(
            crate::table_view::SetLent::new(&keys, FaceLink::UNNAMED),
            &declare(4, "t/c"),
            &HashMap::new(),
            false,
            &mut news
        ));
        assert!(peer.take_lost(
            crate::table_view::SetLent::new(&keys, FaceLink::UNNAMED),
            &mut news
        ));
        assert_eq!(
            told(&news),
            (LivelinessSampleKind::Delete, "t/c".to_string())
        );
        assert!(
            !peer.take_lost(
                crate::table_view::SetLent::new(&keys, FaceLink::UNNAMED),
                &mut news
            ),
            "none left"
        );
    }

    /// A token's news holds its key in a buffer of the static policy on every profile, so writing
    /// it takes no heap: a key at the bound is held whole, and one past it is refused. Turned red
    /// by a news whose key is the profile's growable text, which takes a key past the bound.
    #[cfg(feature = "storage-profile")]
    #[test]
    fn a_token_news_holds_its_key_to_the_bound_on_every_profile() {
        let mut news = TokenNews::default();
        let at_bound = "k".repeat(caps::MAX_KEYEXPR_BYTES);
        assert!(news.write(
            LivelinessSampleKind::Put,
            &at_bound,
            None,
            3,
            false,
            FaceLink::UNNAMED
        ));
        let sample = news.sample();
        assert_eq!(
            (sample.kind, sample.keyexpr, sample.token_id),
            (LivelinessSampleKind::Put, at_bound.as_str(), 3)
        );
        let past = "k".repeat(caps::MAX_KEYEXPR_BYTES + 1);
        assert!(
            !news.write(
                LivelinessSampleKind::Delete,
                &past,
                None,
                4,
                false,
                FaceLink::UNNAMED
            ),
            "a key past the bound was held"
        );
    }

    #[test]
    fn undecl_token_dispatches_delete_sample_using_remembered_keyexpr() {
        let mut reg = LivelinessSubscriberRegistry::new();
        let sink: Arc<Mutex<Vec<_>>> = Arc::new(Mutex::new(Vec::new()));
        reg.register(
            1,
            "liveliness/svc/api",
            false,
            make_subscriber(sink.clone()),
        )
        .unwrap();

        let decl =
            DeclareOwnedVariant::CodecZenohDeclToken(decl_token(7, 0, Some("liveliness/svc/api")));
        reg.dispatch_declare(&decl, &HashMap::new());

        let undecl = DeclareOwnedVariant::CodecZenohUndeclToken(undecl_token(7));
        reg.dispatch_declare(&undecl, &HashMap::new());

        let captured = sink.lock().unwrap().clone();
        assert_eq!(captured.len(), 2);
        assert_eq!(captured[1].0, LivelinessSampleKind::Delete);
        assert_eq!(
            captured[1].1, "liveliness/svc/api",
            "Delete keyexpr resolved from remembered DeclToken arrival",
        );
        assert_eq!(captured[1].2, 7);
        assert_eq!(
            reg.peer_token_count(),
            0,
            "UndeclToken arrival removes the (id, keyexpr) entry",
        );
    }

    /// A repeat of a held token id is silent whatever it carries: one whose keyexpr is past the
    /// peer's key quota is kept out as a repeat, not refused, so no refusal is counted for it, as
    /// zenoh asks only whether the id is vacant. The CONTROL is a NEW id past the quota, refused
    /// and counted. Turned red by a bind that refuses a key past the quota before it asks whether
    /// a token's id is held (`RemoteDeclPeer::bind`).
    #[cfg(feature = "storage-profile")]
    #[test]
    fn a_repeat_of_a_held_token_past_the_key_quota_is_silent_and_refuses_nothing() {
        let mut reg = LivelinessSubscriberRegistry::new();
        let sink: Arc<Mutex<Vec<_>>> = Arc::new(Mutex::new(Vec::new()));
        reg.register(1, "t/a", false, make_subscriber(sink.clone()))
            .unwrap();
        let mut limits = crate::limits::SessionLimits::defaults();
        // A build that keeps its own key quota alone is held to it, the keys past it made longer.
        if limits
            .select_max_keyexpr_bytes(crate::limit_binding::Quota::at_most(8))
            .is_err()
        {
            use crate::limit_binding::LimitSpec;
            assert!(
                crate::limits::MaxKeyexprBytes::DOMAIN.is_singleton(),
                "only a build that keeps its own key quota refuses eight bytes"
            );
        }
        let quota = limits.max_keyexpr_bytes_held();
        let past = "q".repeat(quota.get().most().expect("a key quota is a count of bytes"));
        let (repeat, new) = (alloc::format!("t/a/{past}"), alloc::format!("t/b/{past}"));
        reg.limit_peer_keys_to(quota);

        for (id, key) in [(7u64, "t/a"), (7, repeat.as_str()), (8, new.as_str())] {
            reg.dispatch_declare(
                &DeclareOwnedVariant::CodecZenohDeclToken(decl_token(id, 0, Some(key))),
                &HashMap::new(),
            );
        }
        let told: Vec<(LivelinessSampleKind, String)> = sink
            .lock()
            .unwrap()
            .iter()
            .map(|(kind, key, ..)| (*kind, key.clone()))
            .collect();
        assert_eq!(told, [(LivelinessSampleKind::Put, "t/a".to_string())]);
        assert_eq!(reg.peer_token_count(), 1, "the first declaration of id 7");
        assert_eq!(
            reg.peer_token_refusals(),
            1,
            "the new id past the quota alone is refused"
        );
    }

    /// R311y769 (`liveliness-subscriber`) — a REPEATED `DeclToken` naming an id
    /// the peer already declared fires NOTHING. zenoh wraps the entire arm in
    /// `if let Entry::Vacant(e) = state.remote_tokens.entry(m.id)`
    /// (`zenoh/src/api/session.rs`
    /// @ `if let Entry::Vacant(e) = state.remote_tokens.entry(m.id)`), so an
    /// OCCUPIED id neither re-inserts
    /// nor calls the subscriber back: an application counting presence is never
    /// told the same token appeared twice.
    ///
    /// DISCRIMINATING ON THE KEYEXPR, not only the count. The second declare
    /// names a DIFFERENT keyexpr, and the later Delete must still carry the
    /// FIRST one — an implementation that suppressed the callback but still
    /// overwrote the table would satisfy a count-only assertion and then name
    /// the wrong keyexpr as dead. `Entry::Vacant` suppresses both.
    #[cfg(feature = "keyexpr-wildcard-double")]
    #[test]
    fn a_repeated_decl_token_for_a_known_id_fires_no_second_put() {
        let mut reg = LivelinessSubscriberRegistry::new();
        let sink: Arc<Mutex<Vec<_>>> = Arc::new(Mutex::new(Vec::new()));
        reg.register(1, "liveliness/**", false, make_subscriber(sink.clone()))
            .unwrap();

        reg.dispatch_declare(
            &DeclareOwnedVariant::CodecZenohDeclToken(decl_token(7, 0, Some("liveliness/first"))),
            &HashMap::new(),
        );
        assert_eq!(
            sink.lock().unwrap().len(),
            1,
            "precondition: the first declare fires"
        );

        reg.dispatch_declare(
            &DeclareOwnedVariant::CodecZenohDeclToken(decl_token(7, 0, Some("liveliness/second"))),
            &HashMap::new(),
        );
        assert_eq!(
            sink.lock().unwrap().len(),
            1,
            "a DeclToken for an already-known id fires no second Put",
        );
        assert_eq!(
            reg.peer_token_count(),
            1,
            "and it adds no second table entry",
        );

        reg.dispatch_declare(
            &DeclareOwnedVariant::CodecZenohUndeclToken(undecl_token(7)),
            &HashMap::new(),
        );
        let captured = sink.lock().unwrap().clone();
        assert_eq!(captured.len(), 2);
        assert_eq!(
            (captured[1].0, captured[1].1.as_str()),
            (LivelinessSampleKind::Delete, "liveliness/first"),
            "the occupied entry was NOT overwritten, so the Delete names the \
             keyexpr the token was actually declared on",
        );
    }

    /// The ANTI-VACUITY twin of the gate above: a DISTINCT id declared after the
    /// first still fires. Without it, "no second Put" would be satisfied by a
    /// registry that had stopped firing Puts altogether.
    #[cfg(feature = "keyexpr-wildcard-double")]
    #[test]
    fn a_second_distinct_token_id_still_fires_its_own_put() {
        let mut reg = LivelinessSubscriberRegistry::new();
        let sink: Arc<Mutex<Vec<_>>> = Arc::new(Mutex::new(Vec::new()));
        reg.register(1, "liveliness/**", false, make_subscriber(sink.clone()))
            .unwrap();

        for (id, ke) in [(7u64, "liveliness/first"), (8, "liveliness/second")] {
            reg.dispatch_declare(
                &DeclareOwnedVariant::CodecZenohDeclToken(decl_token(id, 0, Some(ke))),
                &HashMap::new(),
            );
        }
        let captured = sink.lock().unwrap().clone();
        assert_eq!(captured.len(), 2, "two distinct ids are two Puts");
        assert_eq!(captured[1].1, "liveliness/second");
        assert_eq!(reg.peer_token_count(), 2);
    }

    /// A peer's tokens forgotten in place, their table handed to the next peer, take with them
    /// every token declared by its keyexpr: the next peer's token on the same keyexpr is told as a
    /// first, not dropped as a repeat.
    #[cfg(feature = "storage-profile")]
    #[cfg(feature = "keyexpr-wildcard-double")]
    #[test]
    fn a_forgotten_peer_holds_no_token_declared_by_its_keyexpr() {
        let mut reg = LivelinessSubscriberRegistry::new();
        let sink: Arc<Mutex<Vec<_>>> = Arc::new(Mutex::new(Vec::new()));
        reg.register(1, "liveliness/**", false, make_subscriber(sink.clone()))
            .unwrap();
        for _ in 0..2 {
            reg.dispatch_declare(
                &DeclareOwnedVariant::CodecZenohDeclToken(decl_token(
                    0,
                    0,
                    Some("liveliness/first"),
                )),
                &HashMap::new(),
            );
            let tokens: &mut RemoteTokens = reg.peer.kind_mut();
            tokens.forget(&reg.keys);
        }
        let captured = sink.lock().unwrap();
        assert_eq!(
            captured
                .iter()
                .map(|(kind, key, _)| (*kind, key.as_str()))
                .collect::<Vec<_>>(),
            [
                (LivelinessSampleKind::Put, "liveliness/first"),
                (LivelinessSampleKind::Put, "liveliness/first"),
            ],
            "each peer's token is told"
        );
    }

    /// Tokens a node declares by their keyexpr (the id `0` of each) are a token for each
    /// keyexpr and not one id declared again: every one is told, and a retraction by keyexpr
    /// retracts its own.
    #[cfg(feature = "sourced-tokens")]
    #[test]
    fn tokens_declared_by_keyexpr_are_one_token_for_each_keyexpr() {
        let mut reg = LivelinessSubscriberRegistry::new();
        let sink: Arc<Mutex<Vec<_>>> = Arc::new(Mutex::new(Vec::new()));
        // A subscriber on each key, both into one sink, so the sink reads the order the tokens
        // are told in.
        for (subscriber, key) in [(1u64, "liveliness/first"), (2, "liveliness/second")] {
            reg.register(subscriber, key, false, make_subscriber(sink.clone()))
                .unwrap();
        }
        for key in ["liveliness/first", "liveliness/second", "liveliness/first"] {
            reg.dispatch_declare(
                &DeclareOwnedVariant::CodecZenohDeclToken(decl_token(0, 0, Some(key))),
                &HashMap::new(),
            );
        }
        {
            let captured = sink.lock().unwrap();
            assert_eq!(
                captured
                    .iter()
                    .map(|(kind, key, _)| (*kind, key.as_str()))
                    .collect::<Vec<_>>(),
                [
                    (LivelinessSampleKind::Put, "liveliness/first"),
                    (LivelinessSampleKind::Put, "liveliness/second"),
                ],
                "each keyexpr is told once, the repeat of the first not again"
            );
            assert_ne!(
                captured[0].2, captured[1].2,
                "each is held under an id of its own"
            );
        }
        assert_eq!(reg.peer_token_count(), 2);
        sink.lock().unwrap().clear();
        let retract = |key: &str| fx::stamped(fx::declare(fx::undecl_token_naming(0, 0, key))).body;
        reg.dispatch_declare(&retract("liveliness/first"), &HashMap::new());
        reg.dispatch_declare(&retract("liveliness/second"), &HashMap::new());
        let captured = sink.lock().unwrap().clone();
        assert_eq!(
            captured
                .iter()
                .map(|(kind, key, _)| (*kind, key.as_str()))
                .collect::<Vec<_>>(),
            [
                (LivelinessSampleKind::Delete, "liveliness/first"),
                (LivelinessSampleKind::Delete, "liveliness/second"),
            ]
        );
        assert_eq!(reg.peer_token_count(), 0);
    }

    /// R311y769 (`liveliness-subscriber`) — an `UndeclToken` for an id this
    /// registry never saw falls back to the keyexpr its OWN `ext_wire_expr`
    /// carries and still delivers the Delete. zenoh's `else if
    /// m.ext_wire_expr.wire_expr != WireExpr::empty()` branch
    /// (`zenoh/src/api/session.rs`
    /// @ `} else if m.ext_wire_expr.wire_expr != WireExpr::empty() {`)
    /// is the whole of this: a retraction
    /// that names its keyexpr does not need the declaration to have been
    /// observed, which is what a SOURCED token (`id == 0`, keyexpr IS the
    /// identity) always looks like.
    ///
    /// The message is a peer's sourced retraction, built apart from the writer
    /// (`wz_session_core_test_support::undecl_token_naming`).
    #[cfg(all(
        feature = "keyexpr-wildcard-double",
        feature = "unheld-token-retraction"
    ))]
    #[test]
    fn an_undecl_token_for_an_unknown_id_falls_back_to_its_ext_keyexpr() {
        let mut reg = LivelinessSubscriberRegistry::new();
        let sink: Arc<Mutex<Vec<_>>> = Arc::new(Mutex::new(Vec::new()));
        reg.register(1, "liveliness/**", false, make_subscriber(sink.clone()))
            .unwrap();

        let body = fx::stamped(fx::declare(fx::undecl_token_naming(
            0,
            0,
            "liveliness/svc/api",
        )))
        .body;
        let DeclareOwnedVariant::CodecZenohUndeclToken(ref undecl) = body else {
            unreachable!("the fixture is an UndeclToken")
        };
        assert_eq!(
            undecl.id, 0,
            "precondition: a sourced retraction carries no id, so the table \
             lookup CANNOT be what resolves it",
        );
        assert_eq!(
            reg.peer_token_count(),
            0,
            "precondition: no declaration was ever observed for it",
        );

        reg.dispatch_declare(&body, &HashMap::new());

        let captured = sink.lock().unwrap().clone();
        assert_eq!(
            captured.len(),
            1,
            "the retraction is delivered, not dropped"
        );
        assert_eq!(
            (captured[0].0, captured[0].1.as_str()),
            (LivelinessSampleKind::Delete, "liveliness/svc/api"),
            "the Delete names the keyexpr the ext_wire_expr carried",
        );
    }

    /// The negative arm that keeps the fallback honest: an id-only `UndeclToken`
    /// for an unknown id has NO ext to fall back to and still fires nothing.
    /// zenoh's `else if` guards on a non-empty `ext_wire_expr` for exactly this
    /// reason — without the guard the fallback would fabricate a Delete for a
    /// keyexpr nobody named.
    #[test]
    fn an_undecl_token_for_an_unknown_id_with_no_ext_still_fires_nothing() {
        let mut reg = LivelinessSubscriberRegistry::new();
        let sink: Arc<Mutex<Vec<_>>> = Arc::new(Mutex::new(Vec::new()));
        reg.register(1, "liveliness/**", false, make_subscriber(sink.clone()))
            .unwrap();

        reg.dispatch_declare(
            &DeclareOwnedVariant::CodecZenohUndeclToken(undecl_token(99)),
            &HashMap::new(),
        );
        assert!(
            sink.lock().unwrap().is_empty(),
            "an unknown id with no ext_wire_expr names nothing to retract",
        );
    }

    /// The PRECEDENCE leg: when the id IS known, the REMEMBERED keyexpr wins and
    /// the ext is not consulted. zenoh reaches the ext only in the `else` of the
    /// successful `remote_tokens.remove` (`api/session.rs:2665-2679`), so a
    /// retraction whose ext disagrees with the observed declaration retracts what
    /// was actually declared.
    #[cfg(feature = "keyexpr-wildcard-double")]
    #[test]
    fn a_known_id_retracts_by_its_remembered_keyexpr_not_the_ext() {
        let mut reg = LivelinessSubscriberRegistry::new();
        let sink: Arc<Mutex<Vec<_>>> = Arc::new(Mutex::new(Vec::new()));
        reg.register(1, "liveliness/**", false, make_subscriber(sink.clone()))
            .unwrap();

        reg.dispatch_declare(
            &DeclareOwnedVariant::CodecZenohDeclToken(decl_token(
                7,
                0,
                Some("liveliness/declared"),
            )),
            &HashMap::new(),
        );
        sink.lock().unwrap().clear();

        let mut body = fx::stamped(fx::declare(fx::undecl_token_naming(
            0,
            0,
            "liveliness/from-the-ext",
        )))
        .body;
        let DeclareOwnedVariant::CodecZenohUndeclToken(ref mut undecl) = body else {
            unreachable!("the fixture is an UndeclToken")
        };
        undecl.id = 7;

        reg.dispatch_declare(&body, &HashMap::new());

        let captured = sink.lock().unwrap().clone();
        assert_eq!(captured.len(), 1);
        assert_eq!(
            (captured[0].0, captured[0].1.as_str()),
            (LivelinessSampleKind::Delete, "liveliness/declared"),
            "the observed declaration wins; the ext is the FALLBACK, not an \
             override",
        );
    }

    /// The fallback resolves an ALIASED ext through the peer table, which is why
    /// it funnels through
    /// [`resolve_ext_keyexpr`](crate::declare_ext_keyexpr::resolve_ext_keyexpr)
    /// (alias-capable) rather than the literal-only `read_ext_keyexpr`.
    ///
    /// The second leg is the anti-vacuity one: the SAME message against an EMPTY
    /// table fires nothing, so the first leg measures the table rather than the
    /// suffix bytes. A build without `unheld-token-retraction` has no fallback.
    #[cfg(feature = "unheld-token-retraction")]
    #[test]
    fn the_fallback_resolves_an_aliased_ext_through_the_peer_table() {
        use crate::declare_ext_keyexpr::KEYEXPR_EXT_HEADER;
        use wz_codecs::ext_entry::{ExtEntryOwned, ExtEntryOwnedVariant};
        use wz_codecs::ext_zbuf::ExtZbufOwned;

        // inner_header 0x03 (local + suffix), VLE id 0x07, suffix "dev".
        let aliased = || ExtEntryOwned {
            header: KEYEXPR_EXT_HEADER,
            body: ExtEntryOwnedVariant::CodecZenohExtZbuf(ExtZbufOwned {
                value_len: 5,
                value: crate::codec_owned::owned_bytes(&[0x03, 0x07, b'd', b'e', b'v']).unwrap(),
            }),
        };
        let msg = || {
            let mut u = undecl_token(0);
            u.header |= 0x80; // Z: the inner declaration carries an ext chain
            u.extensions = Some(crate::held_list::one_entry(aliased())).into();
            DeclareOwnedVariant::CodecZenohUndeclToken(u)
        };

        let mut peer = HashMap::new();
        peer.insert(7u64, "liveliness/".to_string());

        let mut reg = LivelinessSubscriberRegistry::new();
        let sink: Arc<Mutex<Vec<_>>> = Arc::new(Mutex::new(Vec::new()));
        reg.register(1, "liveliness/dev", false, make_subscriber(sink.clone()))
            .unwrap();
        reg.dispatch_declare(&msg(), &peer);
        let captured = sink.lock().unwrap().clone();
        assert_eq!(captured.len(), 1);
        assert_eq!(
            (captured[0].0, captured[0].1.as_str()),
            (LivelinessSampleKind::Delete, "liveliness/dev"),
            "the aliased ext composes the peer's mapping with the suffix",
        );

        let mut bare = LivelinessSubscriberRegistry::new();
        let unresolved: Arc<Mutex<Vec<_>>> = Arc::new(Mutex::new(Vec::new()));
        bare.register(
            1,
            "liveliness/dev",
            false,
            make_subscriber(unresolved.clone()),
        )
        .unwrap();
        bare.dispatch_declare(&msg(), &HashMap::new());
        assert!(
            unresolved.lock().unwrap().is_empty(),
            "an alias the peer never declared resolves to nothing, so no Delete \
             is fabricated",
        );
    }

    #[test]
    fn non_matching_keyexpr_does_not_fire_callback() {
        let mut reg = LivelinessSubscriberRegistry::new();
        let sink: Arc<Mutex<Vec<_>>> = Arc::new(Mutex::new(Vec::new()));
        reg.register(1, "alpha/*", false, make_subscriber(sink.clone()))
            .unwrap();

        let body =
            DeclareOwnedVariant::CodecZenohDeclToken(decl_token(5, 0, Some("beta/instance")));
        reg.dispatch_declare(&body, &HashMap::new());

        assert!(
            sink.lock().unwrap().is_empty(),
            "DeclToken on a non-matching keyexpr must not fan",
        );
        assert_eq!(
            reg.peer_token_count(),
            1,
            "peer-token table still records the arrival; only the subscriber fan was filtered",
        );
    }

    #[test]
    fn unresolvable_mapping_id_drops_dispatch() {
        let mut reg = LivelinessSubscriberRegistry::new();
        let fired = Arc::new(AtomicUsize::new(0));
        let fired_for_cb = fired.clone();
        reg.register(
            1,
            "**",
            false,
            BoxedLivelinessSampleSink::new(move |_| {
                fired_for_cb.fetch_add(1, Ordering::SeqCst);
            }),
        )
        .unwrap();
        // mapping_id=55 with no peer-keyexpr table entry → resolve_wireexpr returns None.
        let body = DeclareOwnedVariant::CodecZenohDeclToken(decl_token(1, 55, None));
        reg.dispatch_declare(&body, &HashMap::new());
        assert_eq!(
            fired.load(Ordering::SeqCst),
            0,
            "unresolvable mapping_id must drop dispatch; no fire, no peer-token entry",
        );
        assert_eq!(reg.peer_token_count(), 0);
    }

    #[cfg(feature = "keyexpr-wildcard-single")]
    #[test]
    fn aliased_keyexpr_resolves_through_peer_table() {
        let mut reg = LivelinessSubscriberRegistry::new();
        let sink: Arc<Mutex<Vec<_>>> = Arc::new(Mutex::new(Vec::new()));
        reg.register(1, "liveliness/*", false, make_subscriber(sink.clone()))
            .unwrap();

        // Peer declared mapping_id=10 → "liveliness".
        let mut table = HashMap::new();
        table.insert(10u64, "liveliness".to_string());

        // DeclToken with mapping_id=10 + suffix="/dev42" composes to
        // "liveliness/dev42" through resolve_wireexpr.
        let body = DeclareOwnedVariant::CodecZenohDeclToken(decl_token(99, 10, Some("/dev42")));
        reg.dispatch_declare(&body, &table);

        let captured = sink.lock().unwrap().clone();
        assert_eq!(captured.len(), 1);
        assert_eq!(captured[0].1, "liveliness/dev42");
        assert_eq!(captured[0].2, 99);
    }

    #[cfg(all(
        feature = "keyexpr-wildcard-single",
        feature = "keyexpr-wildcard-double"
    ))]
    #[test]
    fn multiple_subscribers_fire_in_registration_order_on_overlap() {
        let mut reg = LivelinessSubscriberRegistry::new();
        let sink1: Arc<Mutex<Vec<_>>> = Arc::new(Mutex::new(Vec::new()));
        let sink2: Arc<Mutex<Vec<_>>> = Arc::new(Mutex::new(Vec::new()));
        reg.register(1, "**", false, make_subscriber(sink1.clone()))
            .unwrap();
        reg.register(2, "alpha/*", false, make_subscriber(sink2.clone()))
            .unwrap();

        let body = DeclareOwnedVariant::CodecZenohDeclToken(decl_token(3, 0, Some("alpha/one")));
        reg.dispatch_declare(&body, &HashMap::new());

        assert_eq!(sink1.lock().unwrap().len(), 1, "** catches all");
        assert_eq!(sink2.lock().unwrap().len(), 1, "alpha/* catches alpha/one");
    }

    /// R311xx — history_complete flips on the responder's
    /// `Declare(DeclFinal)` (echoing the subscriber's interest_id), and
    /// the `slot.history` guard keeps it meaningful only for
    /// history-enabled subscribers (a `history=false` slot stays `false`
    /// even if a DeclFinal echoes its id). Replaces the pre-R311xx test
    /// that wrongly drove completion from an `Interest(Final)` the
    /// responder never sends.
    #[test]
    fn declare_final_marks_history_complete_only_for_history_subscribers() {
        let mut reg = LivelinessSubscriberRegistry::new();
        let sink: Arc<Mutex<Vec<_>>> = Arc::new(Mutex::new(Vec::new()));
        reg.register(1, "a", true, make_subscriber(sink.clone()))
            .unwrap();
        reg.register(2, "b", false, make_subscriber(sink.clone()))
            .unwrap();

        // The responder's CURRENT-replay terminator: one Declare(DeclFinal)
        // per subscriber id, echoing that subscriber's interest_id.
        let messages = vec![
            NetworkMessage::Declare(Box::new(declare_envelope_decl_final_with_interest(1))),
            NetworkMessage::Declare(Box::new(declare_envelope_decl_final_with_interest(2))),
        ];
        reg.dispatch_messages(&messages, &HashMap::new());

        assert!(
            reg.history_complete(1),
            "history-enabled subscriber observes history_complete after Declare(DeclFinal)",
        );
        assert!(
            !reg.history_complete(2),
            "history=false subscriber stays false even if a DeclFinal echoes its id \
             (the slot.history guard — replay was not requested)",
        );
    }

    /// R311xx — an inbound `Interest` is the responder's concern
    /// (`LocalTokenRegistry`), never the subscriber's: it must not touch
    /// `history_complete` regardless of mode. (Pre-R311xx an
    /// `Interest(Final)` wrongly flipped completion; the real terminator
    /// is the `Declare(DeclFinal)` covered above.)
    #[test]
    fn inbound_interest_is_ignored_by_subscriber_registry() {
        let mut reg = LivelinessSubscriberRegistry::new();
        let sink: Arc<Mutex<Vec<_>>> = Arc::new(Mutex::new(Vec::new()));
        reg.register(1, "x", true, make_subscriber(sink.clone()))
            .unwrap();

        let interest = Interest {
            header: 0x19 | 0x40, // FUTURE
            interest_id: 1,
            header_c_or_f: crate::interest_build::interest_body_arm(
                false,
                true,
                InterestBody {
                    header: 0x01 | 0x08 | 0x10 | 0x40,
                    keyexpr: Some(Wireexpr {
                        body: WireexprVariant::WireexprLocal(WireexprLocal {
                            id: 0,
                            suffix_len: Some(1).into(),
                            suffix: Some(sce_forge_runtime::codec::Text::try_from("x").unwrap())
                                .into(),
                        }),
                    })
                    .into(),
                },
            ),
            extensions: Default::default(),
        }
        .try_into_owned_in::<crate::transport_profile::TransportStorage>()
        .unwrap();
        let messages = vec![NetworkMessage::Interest(interest)];
        reg.dispatch_messages(&messages, &HashMap::new());

        assert!(
            !reg.history_complete(1),
            "an inbound Interest must not flip history_complete (responder's concern)",
        );
    }

    /// R311xx (diagnose-first) — the RESPONDER terminates a CURRENT
    /// replay with `Declare(DeclareFinal){interest_id}`, NOT
    /// `Interest(Final)`: see the final reply the responder writes
    /// (`LentDeclaration::FinalReply`) and pico `_z_interest_process_declare_final`
    /// (`vendor/zenoh-pico/src/session/interest.c:508`); the sibling
    /// `_z_interest_process_interest_final` (interest.c:524) is a TODO
    /// no-op. A history-subscriber must flip `history_complete` on that
    /// inbound `Declare(DeclFinal)` whose `interest_id` echoes its own,
    /// exactly as the liveliness-GET registry fires its final
    /// ([`crate::declare::liveliness_get`] `fire_final_for`).
    #[test]
    fn history_complete_fires_on_responder_declare_final() {
        let mut reg = LivelinessSubscriberRegistry::new();
        let sink: Arc<Mutex<Vec<_>>> = Arc::new(Mutex::new(Vec::new()));
        reg.register(1, "live/**", true, make_subscriber(sink.clone()))
            .unwrap();

        // The responder's terminator: Declare(DeclFinal) carrying our
        // interest_id (the final reply's interest_id = Some(1)).
        let decl_final = declare_envelope_decl_final_with_interest(1);
        let messages = vec![NetworkMessage::Declare(Box::new(decl_final))];
        reg.dispatch_messages(&messages, &HashMap::new());

        assert!(
            reg.history_complete(1),
            "history-subscriber must flip history_complete on the responder's \
             Declare(DeclFinal), not on an Interest(Final) the responder never sends",
        );
    }

    #[test]
    fn other_declare_arms_are_noops() {
        let mut reg = LivelinessSubscriberRegistry::new();
        let sink: Arc<Mutex<Vec<_>>> = Arc::new(Mutex::new(Vec::new()));
        reg.register(1, "**", false, make_subscriber(sink.clone()))
            .unwrap();

        // DeclSubscriber + DeclQueryable arms must not route into the
        // liveliness-subscriber registry.
        let messages =
            vec![
                NetworkMessage::Declare(Box::new(declare_envelope_decl_subscriber(
                    decl_subscriber(2, 0, Some("anything")),
                ))),
                NetworkMessage::Declare(Box::new(declare_envelope_decl_queryable(decl_queryable(
                    3,
                    0,
                    Some("anything"),
                )))),
            ];
        reg.dispatch_messages(&messages, &HashMap::new());

        assert!(
            sink.lock().unwrap().is_empty(),
            "non-token Declare arms must not fan into LivelinessSubscriberRegistry",
        );
    }

    /// R311gb (Track 2) — direct exercise of the no-heap fire entry
    /// `dispatch_sample_borrowed`: the MCU path delivers a borrowed
    /// `LivelinessSample` to matching slots with no codec / no
    /// `peer_token_table` (the caller supplies the resolved keyexpr).
    #[test]
    fn dispatch_sample_borrowed_fans_to_matching_slot_no_codec() {
        let mut reg = LivelinessSubscriberRegistry::new();
        let cap: Arc<Mutex<Vec<(LivelinessSampleKind, String, u64)>>> =
            Arc::new(Mutex::new(Vec::new()));
        reg.register(1, "live/dev/3", false, make_subscriber(cap.clone()))
            .unwrap();

        let fired = reg.dispatch_sample_borrowed(LivelinessSampleKind::Put, "live/dev/3", 77);
        assert_eq!(fired, 1);
        let got = cap.lock().unwrap();
        assert_eq!(got.len(), 1);
        assert_eq!(got[0].0, LivelinessSampleKind::Put);
        assert_eq!(got[0].1, "live/dev/3");
        assert_eq!(got[0].2, 77);
    }

    /// A liveliness subscriber restricted to some links is told a peer's token only through a
    /// face whose link it names: the token's `Put` and its `Delete` at the link's loss reach it
    /// through slot 1, and through slot 2 or an unnamed face reach only the unrestricted
    /// subscriber beside it. Red on `&& admits(slot.links)` dropped from the table's
    /// `fire_matching` (the far and unnamed faces tell the restricted row), or on the face the set
    /// lends the token view (`SetLent`) read as `FaceLink::UNNAMED` by
    /// `dispatch_declare_historical` (the near face tells it no `Put`).
    #[cfg(feature = "link-sets")]
    #[test]
    fn a_restricted_subscriber_hears_a_peers_token_only_through_a_face_its_links_name() {
        let keys = crate::bounded::InlineKeys;
        use crate::link_restriction::{LinkRestriction, LinkSlot};
        let near = FaceLink::of(LinkSlot::new(1));
        let far = FaceLink::of(LinkSlot::new(2));
        let restricted: Arc<Mutex<Vec<(LivelinessSampleKind, String, u64)>>> =
            Arc::new(Mutex::new(Vec::new()));
        let open: Arc<Mutex<Vec<(LivelinessSampleKind, String, u64)>>> =
            Arc::new(Mutex::new(Vec::new()));
        let mut table: LivelinessSubscriberTable<BoxedLivelinessSampleSink> =
            LivelinessSubscriberTable::with_sink_backing();
        let links = RowLinks::of(LinkRestriction::only([1]).expect("one slot"));
        assert!(table
            .register_unreplayed_linked(1, "t/a", false, links, make_subscriber(restricted.clone()))
            .unwrap());
        assert!(table
            .register_unreplayed(2, "t/*", false, make_subscriber(open.clone()))
            .unwrap());
        for (face, heard) in [(near, true), (far, false), (FaceLink::UNNAMED, false)] {
            restricted.lock().unwrap().clear();
            open.lock().unwrap().clear();
            let mut decls = RemoteDeclPeer::<Profile>::default();
            let mut peer = crate::table_view::TableViewMut::from_set(
                decls.kind_mut::<super::super::remote::kinds::Token>(),
                crate::table_view::SetLent::new(&keys, face),
            );
            assert_eq!(peer.lent_parts().1.parts().1, face);
            peer.dispatch_declare_historical(
                &mut table,
                &mut (),
                &DeclareOwnedVariant::CodecZenohDeclToken(decl_token(5, 0, Some("t/a"))),
                &HashMap::new(),
                false,
            );
            let flushed = peer.flush_on_link_loss_while(&mut table, &mut (), &mut || true);
            assert_eq!(flushed, (1, true));
            let both = vec![
                (LivelinessSampleKind::Put, "t/a".to_string(), 5),
                (LivelinessSampleKind::Delete, "t/a".to_string(), 5),
            ];
            assert_eq!(*open.lock().unwrap(), both, "{face:?}");
            let expected = if heard { both } else { Vec::new() };
            assert_eq!(*restricted.lock().unwrap(), expected, "{face:?}");
        }
    }

    /// R311xx — integrated responder->subscriber proof across BOTH
    /// liveliness registries (the wiring the isolated unit tests +
    /// [`history_complete_fires_on_responder_declare_final`] could not
    /// give): a [`LocalTokenRegistry`] holding a token receives the
    /// history-subscriber's CurrentFuture Interest, writes the
    /// current-token replay as the wire
    /// `Declare(DeclToken)`+`Declare(DeclFinal)` the sink emits, which drives
    /// the subscriber to (a) fire the current token as a PUT sample AND
    /// (b) flip `history_complete` on the terminating `DeclFinal`. This
    /// exercises both R311xx fixes together: the responder gates the
    /// replay on the CURRENT bit, and the subscriber completes the
    /// snapshot on the `DeclFinal` (not an `Interest(Final)`).
    #[cfg(all(
        feature = "storage-profile",
        feature = "liveliness-token",
        feature = "keyexpr-wildcard-double"
    ))]
    #[test]
    fn responder_replay_drives_subscriber_put_and_history_complete() {
        use crate::declare::local_token::{answer, LocalTokenRegistry};
        use crate::link_restriction::FaceLink;
        use crate::response_sink::DeclareReplySink;
        use crate::transport_profile::owned::InterestOwned;
        use wz_codecs::interest_body::InterestBodyOwned;
        use wz_codecs::wireexpr::{WireexprOwned, WireexprOwnedVariant};
        use wz_codecs::wireexpr_local::WireexprLocalOwned;

        // Responder: holds one token, receives the subscriber's
        // CurrentFuture (C|F) tokens Interest, writes the replay.
        let mut responder = LocalTokenRegistry::new();
        responder.register(9, "live/dev1").unwrap();

        let sub_interest_id = 3u64;
        let interest = InterestOwned {
            header: 0x19 | 0x20 | 0x40, // CurrentFuture: CURRENT + FUTURE
            interest_id: sub_interest_id,
            header_c_or_f: crate::interest_build::interest_body_arm(
                true,
                true,
                InterestBodyOwned {
                    header: 0x08, // tokens
                    keyexpr: Some(WireexprOwned {
                        body: WireexprOwnedVariant::WireexprLocal(WireexprLocalOwned {
                            id: 0,
                            suffix_len: Some(7).into(),
                            suffix: Some(crate::codec_owned::owned_string("live/**").unwrap())
                                .into(),
                        }),
                    })
                    .into(),
                },
            ),
            extensions: Default::default(),
        };
        // The writer of the replay: each answer the responder writes, as the wire `Declare` the
        // link's sink sends for it (`LentDeclaration::TokenReply` / `FinalReply` shape: the
        // interest id echoed, the keyexpr inline).
        struct Wire(core::cell::RefCell<Vec<NetworkMessage>>);
        impl DeclareReplySink for Wire {
            fn send_declare_token_reply(
                &self,
                token_id: u64,
                keyexpr: &str,
                interest_id: u64,
            ) -> crate::response_sink::ReplySent {
                self.0.borrow_mut().push(NetworkMessage::Declare(Box::new(
                    declare_envelope_decl_token_with_interest(
                        decl_token(token_id, 0, Some(keyexpr)),
                        interest_id,
                    ),
                )));
                Ok(())
            }
            fn send_declare_final_reply(
                &self,
                interest_id: u64,
            ) -> crate::response_sink::ReplySent {
                self.0.borrow_mut().push(NetworkMessage::Declare(Box::new(
                    declare_envelope_decl_final_with_interest(interest_id),
                )));
                Ok(())
            }
            #[cfg(feature = "declare-subscriber")]
            fn send_declare_subscriber_reply(
                &self,
                _id: u64,
                _keyexpr: &str,
                _interest_id: u64,
            ) -> crate::response_sink::ReplySent {
                Ok(())
            }
            #[cfg(all(feature = "declare-subscriber", feature = "declare-undeclare"))]
            fn send_undeclare_subscriber_reply(
                &self,
                _subscriber_id: u64,
            ) -> crate::response_sink::ReplySent {
                Ok(())
            }
        }
        let written = Wire(core::cell::RefCell::new(Vec::new()));
        answer(
            &responder,
            FaceLink::UNNAMED,
            &interest,
            &HashMap::new(),
            &written,
        );
        let wire = written.0.into_inner();
        assert_eq!(wire.len(), 2, "the one token and the Final");

        // Subscriber: history=true on live/**, consumes the replay.
        let mut sub = LivelinessSubscriberRegistry::new();
        let cap: Arc<Mutex<Vec<(LivelinessSampleKind, String, u64)>>> =
            Arc::new(Mutex::new(Vec::new()));
        sub.register(
            sub_interest_id,
            "live/**",
            true,
            make_subscriber(cap.clone()),
        )
        .unwrap();
        sub.dispatch_messages(&wire, &HashMap::new());

        // (a) the current token surfaced as a PUT sample...
        let got = cap.lock().unwrap().clone();
        assert_eq!(got.len(), 1, "exactly the one current token replayed");
        assert_eq!(got[0].0, LivelinessSampleKind::Put);
        assert_eq!(got[0].1, "live/dev1");
        assert_eq!(got[0].2, 9);
        // (b) ...and the DeclFinal terminator completed the snapshot.
        assert!(
            sub.history_complete(sub_interest_id),
            "the responder's Declare(DeclFinal) must complete the history snapshot",
        );
    }

    /// The zenoh-pico preset's forms of a peer's declarations, each a build without one of the
    /// session core's switches its defaults turn on; one leg of the core without its defaults
    /// runs them all.
    #[cfg(not(all(
        feature = "unheld-token-retraction",
        feature = "declaration-repeats-once",
        feature = "sourced-tokens",
        feature = "unknown-retraction-count"
    )))]
    mod preset_forms {
        use super::*;

        /// A build without `unheld-token-retraction` (the zenoh-pico preset's) tells nothing of a
        /// retraction of a token it does not hold, even one whose extension names its key, as
        /// zenoh-pico's session drops it; a held token's retraction is still told. The CONTROL is
        /// the held token's `Put` and `Delete` around it. Turned red by the fallback reached in
        /// such a build (the `TELLS_UNHELD_RETRACTION` arm of `retracted_key` dropped).
        #[cfg(not(feature = "unheld-token-retraction"))]
        #[test]
        fn an_undecl_token_for_an_unknown_id_tells_nothing_where_the_build_drops_it() {
            let mut reg = LivelinessSubscriberRegistry::new();
            let sink: Arc<Mutex<Vec<_>>> = Arc::new(Mutex::new(Vec::new()));
            reg.register(1, "t/a", false, make_subscriber(sink.clone()))
                .unwrap();
            let declared = DeclareOwnedVariant::CodecZenohDeclToken(decl_token(7, 0, Some("t/a")));
            let unheld = fx::stamped(fx::declare(fx::undecl_token_naming(0, 0, "t/a"))).body;
            let retracted = DeclareOwnedVariant::CodecZenohUndeclToken(undecl_token(7));
            for record in [&unheld, &declared, &retracted, &unheld] {
                reg.dispatch_declare(record, &HashMap::new());
            }

            let told: Vec<(LivelinessSampleKind, String)> = sink
                .lock()
                .unwrap()
                .iter()
                .map(|(kind, key, ..)| (*kind, key.clone()))
                .collect();
            assert_eq!(
                told,
                [
                    (LivelinessSampleKind::Put, "t/a".to_string()),
                    (LivelinessSampleKind::Delete, "t/a".to_string()),
                ],
                "the unheld retractions told nothing around the held token's two samples"
            );
        }

        /// A build without `sourced-tokens` (the zenoh-pico preset's) holds a token declared by its
        /// keyexpr under the id it came by, `0`, as zenoh-pico keeps a token by its id: a second
        /// keyexpr under `0` is a repeat of the first, told nothing, and a retraction of `0` takes
        /// the first. The CONTROL is the first token's `Put` and `Delete`. Turned red by a token of
        /// id `0` held under an id of the table's own (`RemoteTokens::bound_as`) in such a build.
        #[cfg(not(feature = "sourced-tokens"))]
        #[test]
        fn tokens_declared_by_keyexpr_are_held_under_id_zero_where_the_build_keeps_no_sourced_ids()
        {
            let mut reg = LivelinessSubscriberRegistry::new();
            let sink: Arc<Mutex<Vec<_>>> = Arc::new(Mutex::new(Vec::new()));
            for (subscriber, key) in [(1u64, "liveliness/first"), (2, "liveliness/second")] {
                reg.register(subscriber, key, false, make_subscriber(sink.clone()))
                    .unwrap();
            }
            for key in ["liveliness/first", "liveliness/second"] {
                reg.dispatch_declare(
                    &DeclareOwnedVariant::CodecZenohDeclToken(decl_token(0, 0, Some(key))),
                    &HashMap::new(),
                );
            }
            assert_eq!(reg.peer_token_count(), 1, "the second is a repeat of id 0");
            let retract = fx::stamped(fx::declare(fx::undecl_token_naming(
                0,
                0,
                "liveliness/first",
            )))
            .body;
            reg.dispatch_declare(&retract, &HashMap::new());
            let captured = sink.lock().unwrap().clone();
            assert_eq!(
                captured
                    .iter()
                    .map(|(kind, key, _)| (*kind, key.as_str()))
                    .collect::<Vec<_>>(),
                [
                    (LivelinessSampleKind::Put, "liveliness/first"),
                    (LivelinessSampleKind::Delete, "liveliness/first"),
                ]
            );
            assert_eq!(reg.peer_token_count(), 0);
        }

        /// A build without `declaration-repeats-once` (the zenoh-pico preset's) tells a keyexpr the
        /// peer declares under a second id as a second entity, and each retraction under its own
        /// id, as zenoh-pico's session holds a declaration by its id and kind. The CONTROL is the
        /// table still matching the keyexpr while one row stands. Turned red by a repeat found
        /// again by its keyexpr (`RemoteDeclPeer::told_as`) in such a build.
        #[cfg(not(feature = "declaration-repeats-once"))]
        #[test]
        fn a_keyexpr_declared_under_two_ids_is_told_under_each_where_the_build_keeps_no_repeats() {
            let mut reg = crate::declare::subscriber::RemoteSubscriberRegistry::new();
            let declared: Arc<Mutex<Vec<u64>>> = Arc::new(Mutex::new(Vec::new()));
            let undeclared: Arc<Mutex<Vec<u64>>> = Arc::new(Mutex::new(Vec::new()));
            let declared_for_cb = declared.clone();
            reg.on_subscriber_declared(move |decl| declared_for_cb.lock().unwrap().push(decl.id()))
                .expect("no quota is stated on this table");
            let undeclared_for_cb = undeclared.clone();
            reg.on_subscriber_undeclared(move |id| undeclared_for_cb.lock().unwrap().push(id))
                .expect("no quota is stated on this table");

            let declare = |id: u64| {
                DeclareOwnedVariant::CodecZenohDeclSubscriber(decl_subscriber(
                    id,
                    0,
                    Some("home/temp"),
                ))
            };
            let undeclare =
                |id: u64| DeclareOwnedVariant::CodecZenohUndeclSubscriber(undecl_subscriber(id));
            reg.dispatch_declare(&declare(1), &HashMap::new());
            reg.dispatch_declare(&declare(2), &HashMap::new());
            assert_eq!(
                *declared.lock().unwrap(),
                vec![1, 2],
                "each id is an entity"
            );

            reg.dispatch_declare(&undeclare(1), &HashMap::new());
            assert_eq!(
                *undeclared.lock().unwrap(),
                vec![1],
                "told under its own id"
            );
            assert!(reg.has_matching("home/temp"), "id 2 still declares it");

            reg.dispatch_declare(&undeclare(2), &HashMap::new());
            assert_eq!(*undeclared.lock().unwrap(), vec![1, 2]);
            assert!(!reg.has_matching("home/temp"));
        }

        /// A build without `unknown-retraction-count` (the zenoh-pico preset's) keeps no count of
        /// an undeclaration of an id the table does not hold, and tells it to no one, as
        /// zenoh-pico's session answers it with an error alone; the same undeclaration once the id
        /// is held is told (the CONTROL). Turned red by an `apply_undeclared` that dispatches
        /// whatever `unbind` returned.
        #[cfg(not(feature = "unknown-retraction-count"))]
        #[test]
        fn an_undeclaration_of_an_id_not_held_is_told_to_no_one_where_the_build_counts_none() {
            let mut reg = crate::declare::subscriber::RemoteSubscriberRegistry::new();
            let captured: Arc<Mutex<Vec<u64>>> = Arc::new(Mutex::new(Vec::new()));
            let captured_for_cb = captured.clone();
            reg.on_subscriber_undeclared(move |id| {
                captured_for_cb.lock().unwrap().push(id);
            })
            .expect("no quota is stated on this table");

            let undeclare = DeclareOwnedVariant::CodecZenohUndeclSubscriber(undecl_subscriber(42));
            reg.dispatch_declare(&undeclare, &HashMap::new());
            assert!(
                captured.lock().unwrap().is_empty(),
                "an id never declared is told to no one"
            );
            assert_eq!(
                reg.peer().refusals(),
                0,
                "a miss is not a refused declaration"
            );

            let declare = DeclareOwnedVariant::CodecZenohDeclSubscriber(decl_subscriber(
                42,
                0,
                Some("home/temp"),
            ));
            reg.dispatch_declare(&declare, &HashMap::new());
            reg.dispatch_declare(&undeclare, &HashMap::new());
            assert_eq!(*captured.lock().unwrap(), vec![42], "a held id is told");
        }
    }
}

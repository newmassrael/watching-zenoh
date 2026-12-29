// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! A change of the session's declarations as a peer is told it, generic over the form of its texts
//! alone, and the one walk over its text fields that carries it into another form.

use wz_session_core::declare_form::DeclaredKind;
use wz_session_core::session_tables::{FilterInterest, InterestKind, WireForm};
use wz_session_core::wire_id::{EntityId, ExprId};
#[cfg(feature = "group")]
use wz_session_core::{locality::Locality, session_tables::Plane};

/// How the texts of a change are had in another form: by a holder that copies them out of the
/// tables that lend them, or by one that reads back what it copied. `T` is a text, a key or the
/// rest of one after a declaration, and `K` an entity's key with the form the wire names it by,
/// in the form they are had from.
pub trait Texts<T, K> {
    /// A text in the form it is had in.
    type Out: Copy;
    /// An entity's key in the form it is had in.
    type OutKey: Copy;
    /// `text` in the other form: `None` where it cannot be had there.
    fn text(&mut self, text: T) -> Option<Self::Out>;
    /// `rest`, the end of a text `whole` already had in the other form as `kept`: a holder that
    /// copies takes the tail of `kept` where `whole` ends with `rest`, and copies nothing more.
    fn rest(&mut self, kept: Self::Out, whole: T, rest: T) -> Option<Self::Out>;
    /// An entity's key in the other form: `None` where it cannot be had, or names no key there.
    fn key(&mut self, key: K) -> Option<Self::OutKey>;
}

/// `text` in the other form: the rest of the text `near` names where that is had already, so a
/// text that ends the one beside it takes no copy of its own.
fn beside<T, K, X: Texts<T, K>>(
    texts: &mut X,
    near: Option<(X::Out, T)>,
    text: T,
) -> Option<X::Out> {
    match near {
        Some((kept, whole)) => texts.rest(kept, whole, text),
        None => texts.text(text),
    }
}

/// A write filter's Interest, as a link is asked it: the session core's [`FilterInterest`] with
/// its texts in the form `T`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Interest<T> {
    /// The id the Interest carries.
    pub id: EntityId,
    /// What it asks about.
    pub kind: InterestKind,
    /// The key it asks about.
    pub key: T,
    /// The key expression declaration it names its key by, `0` for none.
    pub mapping_id: ExprId,
    /// Whether it asks the peer for aggregated answers.
    pub aggregate: bool,
    /// The rest of the key after its declaration: the whole key when it names none.
    pub suffix: Option<T>,
}

impl<T: Copy> Interest<T> {
    fn in_form<K, X: Texts<T, K>>(&self, texts: &mut X) -> Option<Interest<X::Out>> {
        let key = texts.text(self.key)?;
        let suffix = match self.suffix {
            Some(suffix) => Some(texts.rest(key, self.key, suffix)?),
            None => None,
        };
        Some(Interest {
            id: self.id,
            kind: self.kind,
            key,
            mapping_id: self.mapping_id,
            aggregate: self.aggregate,
            suffix,
        })
    }
}

impl<T: Copy, K: Copy> Change<T, K> {
    /// Have the change's write filter's Interest name its key whole, by no declaration: what a link
    /// whose peer holds none of the key is asked. What the groups are asked stays. Written where the
    /// change lies, so its sender holds one of it.
    pub fn ask_whole(&mut self) {
        let whole = |interest: &mut Interest<T>| {
            interest.mapping_id = 0;
            interest.suffix = Some(interest.key);
        };
        match self {
            #[cfg(not(feature = "group"))]
            Self::Interest(interest) => whole(interest),
            #[cfg(feature = "group")]
            Self::Filter {
                links: Some(interest),
                ..
            } => whole(interest),
            _ => {}
        }
    }
}

impl<'t> From<FilterInterest<'t>> for Interest<&'t str> {
    fn from(interest: FilterInterest<'t>) -> Self {
        Self {
            id: interest.id,
            kind: interest.kind,
            key: interest.key,
            mapping_id: interest.mapping_id,
            aggregate: interest.aggregate,
            suffix: interest.suffix,
        }
    }
}

impl<'t> From<Interest<&'t str>> for FilterInterest<'t> {
    fn from(interest: Interest<&'t str>) -> Self {
        Self {
            id: interest.id,
            kind: interest.kind,
            key: interest.key,
            mapping_id: interest.mapping_id,
            aggregate: interest.aggregate,
            suffix: interest.suffix,
        }
    }
}

/// A key as the wire carries it: the session core's [`WireForm`] with its text in the form `T`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Wire<T> {
    /// The declaration's id, `0` when the key goes whole.
    pub mapping: ExprId,
    /// The rest of the key.
    pub suffix: T,
}

impl<'t> From<WireForm<'t>> for Wire<&'t str> {
    fn from(form: WireForm<'t>) -> Self {
        Self {
            mapping: form.mapping,
            suffix: form.suffix,
        }
    }
}

impl<'t> From<Wire<&'t str>> for WireForm<'t> {
    fn from(form: Wire<&'t str>) -> Self {
        Self {
            mapping: form.mapping,
            suffix: form.suffix,
        }
    }
}

/// A write filter's ask of each group's members' declarations, as its declaration makes it: the
/// id the filter spent, what it counts, its key and how the session's peers were told that key,
/// the declaration's id and the rest of the key after it.
#[cfg(feature = "group")]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FilterAsk<T> {
    /// The id the filter spent.
    pub id: u64,
    /// What it counts.
    pub plane: Plane,
    /// Its key.
    pub keyexpr: T,
    /// The declaration the peers were told the key by, and the rest of the key after it.
    pub names: (ExprId, Option<T>),
}

#[cfg(feature = "group")]
impl<T: Copy> FilterAsk<T> {
    /// It in the other form, its key read off the text `near` names where that ends with it.
    fn in_form<K, X: Texts<T, K>>(
        &self,
        texts: &mut X,
        near: Option<(X::Out, T)>,
    ) -> Option<FilterAsk<X::Out>> {
        let keyexpr = beside(texts, near, self.keyexpr)?;
        let (mapping, rest) = self.names;
        let rest = match rest {
            Some(rest) => Some(texts.rest(keyexpr, self.keyexpr, rest)?),
            None => None,
        };
        Some(FilterAsk {
            id: self.id,
            plane: self.plane,
            keyexpr,
            names: (mapping, rest),
        })
    }
}

/// What an Interest the session asked the groups asked for, which says whether a group was asked
/// it, and so whether the group is owed its end.
#[cfg(feature = "group")]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Asked {
    /// A write filter's ask of the members' declarations.
    Filter,
    /// A liveliness subscriber's ask of the members' tokens.
    Liveliness,
}

/// What a group is told of an entity retracted, read off the facts its row handed as it went: the
/// traffic it took, its key whole, the form the peers were told that key by, and what its
/// declaration said of it, which goes ahead of its end.
#[cfg(feature = "group")]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct GroupGone<T> {
    /// The traffic it took.
    pub origin: Locality,
    /// Its key whole.
    pub key: T,
    /// The form the peers were told the key by.
    pub wire: Wire<T>,
    /// Whether a queryable answered for the whole of its key.
    pub complete: bool,
}

#[cfg(feature = "group")]
impl<T: Copy> GroupGone<T> {
    fn in_form<K, X: Texts<T, K>>(&self, texts: &mut X) -> Option<GroupGone<X::Out>> {
        let key = texts.text(self.key)?;
        Some(GroupGone {
            origin: self.origin,
            key,
            wire: Wire {
                mapping: self.wire.mapping,
                suffix: texts.rest(key, self.key, self.wire.suffix)?,
            },
            complete: self.complete,
        })
    }
}

/// A change of the session's declarations as a link is told it, one value for every kind and for
/// either way: a declaration or a retraction, its texts in the form `T` and an entity's key, with
/// the form the wire names it by, in the form `K`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Change<T, K> {
    /// A key expression declared as this mapping id.
    Keyexpr(ExprId, T),
    /// A write filter's Interest, where no group is asked.
    #[cfg(not(feature = "group"))]
    Interest(Interest<T>),
    /// A write filter's asks: its Interest, of the links where it holds one (`links`), and its
    /// ask of the groups' members' declarations where its declaration asks the groups (`groups`).
    #[cfg(feature = "group")]
    Filter {
        /// Its Interest of the links.
        links: Option<Interest<T>>,
        /// Its ask of the groups.
        groups: Option<FilterAsk<T>>,
    },
    /// A subscriber, a queryable or a token, its kind as data; a queryable answers for the whole
    /// of its key when `complete`. A group is told it where it takes traffic of `origin`.
    Entity {
        /// Its kind.
        kind: DeclaredKind,
        /// The id it is declared by.
        id: EntityId,
        /// Its key.
        key: K,
        /// Whether a queryable answers for the whole of its key.
        complete: bool,
        /// The traffic it takes.
        #[cfg(feature = "group")]
        origin: Locality,
    },
    /// A liveliness subscriber's Interest, with the tokens alive now when `history`.
    #[cfg(feature = "liveliness")]
    Ask {
        /// The id it carries.
        id: EntityId,
        /// Its key.
        key: T,
        /// The form the wire names the key by.
        form: Wire<T>,
        /// Whether it asks for the tokens alive now.
        history: bool,
    },
    /// An entity whose key the tables name no more: refused.
    Unnamed,
    /// The key expression declaration of this mapping id is retracted.
    KeyexprGone(ExprId),
    /// The Interest of this id ends: on the links where they were asked it (`links`), and on the
    /// groups where it asked them for what `groups` names.
    InterestEnds {
        /// Its id.
        id: u64,
        /// Whether the links were asked it.
        #[cfg(feature = "group")]
        links: bool,
        /// What the groups were asked by it.
        #[cfg(feature = "group")]
        groups: Option<Asked>,
    },
    /// A subscriber, a queryable or a token is retracted, its kind as data, with the declaration
    /// and the rest of the key its retraction names (`names`), for an entity whose declaration
    /// asked to be retracted by its key; what a group is told it by (`groups`), `None` for an
    /// entity no group is told of; and its key whole (`key`), which a face whose peer is told only
    /// what its kept Interests ask is asked by.
    EntityGone {
        /// Its kind.
        kind: DeclaredKind,
        /// The id it was declared by.
        id: EntityId,
        /// The declaration and the rest of the key its retraction names.
        names: Option<(ExprId, T)>,
        /// What a group is told it by.
        #[cfg(feature = "group")]
        groups: Option<GroupGone<T>>,
        /// Its key whole.
        #[cfg(feature = "interest-answer")]
        key: Option<T>,
        /// Its key whole, which a link that names keys in a form of its own names the retraction
        /// by, as it named the declaration; carried into every form, unlike `key`.
        #[cfg(feature = "key-wire-forms")]
        whole: Option<T>,
    },
}

impl<T: Copy, K: Copy> Change<T, K> {
    /// It in the form `texts` has its texts in, a text that ends the one beside it read off that
    /// one's: `None` for a change that has no message (an entity the tables name no more, a write
    /// filter that asks neither the links nor the groups), and where `texts` cannot have a text or
    /// a key. A retraction's key whole is not carried: the faces a change in another form is told
    /// to were asked by it where it was made.
    pub fn in_form<X: Texts<T, K>>(&self, texts: &mut X) -> Option<Change<X::Out, X::OutKey>> {
        Some(match *self {
            Self::Keyexpr(id, key) => Change::Keyexpr(id, texts.text(key)?),
            #[cfg(not(feature = "group"))]
            Self::Interest(interest) => Change::Interest(interest.in_form(texts)?),
            #[cfg(feature = "group")]
            Self::Filter { links, groups } => {
                if links.is_none() && groups.is_none() {
                    return None;
                }
                let (links, near) = match links {
                    Some(interest) => {
                        let kept = interest.in_form(texts)?;
                        (Some(kept), Some((kept.key, interest.key)))
                    }
                    None => (None, None),
                };
                let groups = match groups {
                    Some(ask) => Some(ask.in_form(texts, near)?),
                    None => None,
                };
                Change::Filter { links, groups }
            }
            Self::Entity {
                kind,
                id,
                key,
                complete,
                #[cfg(feature = "group")]
                origin,
            } => Change::Entity {
                kind,
                id,
                key: texts.key(key)?,
                complete,
                #[cfg(feature = "group")]
                origin,
            },
            #[cfg(feature = "liveliness")]
            Self::Ask {
                id,
                key,
                form,
                history,
            } => {
                let kept = texts.text(key)?;
                Change::Ask {
                    id,
                    key: kept,
                    form: Wire {
                        mapping: form.mapping,
                        suffix: texts.rest(kept, key, form.suffix)?,
                    },
                    history,
                }
            }
            Self::Unnamed => return None,
            Self::KeyexprGone(id) => Change::KeyexprGone(id),
            Self::InterestEnds {
                id,
                #[cfg(feature = "group")]
                links,
                #[cfg(feature = "group")]
                groups,
            } => Change::InterestEnds {
                id,
                #[cfg(feature = "group")]
                links,
                #[cfg(feature = "group")]
                groups,
            },
            Self::EntityGone {
                kind,
                id,
                names,
                #[cfg(feature = "group")]
                groups,
                #[cfg(feature = "key-wire-forms")]
                whole,
                ..
            } => {
                // The key a group is told is had first: the rest a link's retraction names is its
                // tail, which takes no copy of its own.
                #[cfg(feature = "group")]
                let (groups, near) = match groups {
                    Some(gone) => {
                        let kept = gone.in_form(texts)?;
                        (Some(kept), Some((kept.key, gone.key)))
                    }
                    None => (None, None),
                };
                #[cfg(not(feature = "group"))]
                let near = None;
                // The key whole is the key a group is told, read off its copy where there is one;
                // the rest a link's retraction names is then its tail.
                #[cfg(feature = "key-wire-forms")]
                let (whole, near) = match whole {
                    Some(text) => {
                        let kept = beside(texts, near, text)?;
                        (Some(kept), near.or(Some((kept, text))))
                    }
                    None => (None, near),
                };
                Change::EntityGone {
                    kind,
                    id,
                    names: match names {
                        Some((mapping, rest)) => Some((mapping, beside(texts, near, rest)?)),
                        None => None,
                    },
                    #[cfg(feature = "group")]
                    groups,
                    #[cfg(feature = "interest-answer")]
                    key: None,
                    #[cfg(feature = "key-wire-forms")]
                    whole,
                }
            }
        })
    }
}

impl<T, K> Change<T, K> {
    /// Whether it is a retraction: told as it is made or not at all, never left to a replay.
    pub fn is_retraction(&self) -> bool {
        matches!(
            self,
            Self::KeyexprGone(_) | Self::InterestEnds { .. } | Self::EntityGone { .. }
        )
    }

    /// Whether it is the retraction of `made`, a declaration in any form of its texts: of the same
    /// key expression's mapping id, of the same entity, its kind and id alike, or the end of the
    /// Interest `made` asks. A declaration not yet told a link and its retraction cancel by it: a
    /// peer told neither holds what a peer told both does.
    pub fn retracts<U, V>(&self, made: &Change<U, V>) -> bool {
        match (self, made) {
            (Self::KeyexprGone(gone), Change::Keyexpr(id, _)) => gone == id,
            (
                Self::EntityGone { kind, id, .. },
                Change::Entity {
                    kind: made_kind,
                    id: made_id,
                    ..
                },
            ) => kind == made_kind && id == made_id,
            (Self::InterestEnds { id, .. }, made) => made.interest_id() == Some(*id),
            _ => false,
        }
    }

    /// The id of the Interest a declaration asks: a write filter's, of the links or, where it asks
    /// none of them, of the groups, which the filter asks by the one id; and a liveliness
    /// subscriber's. `None` for any other change.
    fn interest_id(&self) -> Option<u64> {
        match self {
            #[cfg(not(feature = "group"))]
            Self::Interest(interest) => Some(u64::from(interest.id)),
            #[cfg(feature = "group")]
            Self::Filter { links, groups } => links
                .as_ref()
                .map(|interest| u64::from(interest.id))
                .or_else(|| groups.as_ref().map(|ask| ask.id)),
            #[cfg(feature = "liveliness")]
            Self::Ask { id, .. } => Some(u64::from(*id)),
            _ => None,
        }
    }

    /// Whether the links are told anything of it: a write filter's ask made of the groups alone,
    /// and the end of one, tell them nothing, and move their replays all the same.
    #[cfg(feature = "group")]
    pub fn tells_links(&self) -> bool {
        match self {
            Self::Filter { links, .. } => links.is_some(),
            Self::InterestEnds { links, .. } => *links,
            _ => true,
        }
    }

    /// Whether a group is told anything of it: an ask, its end and an entity's retraction where
    /// the declaration made the groups a part of them, and every other declaration and retraction;
    /// an entity the tables name no more is the links' alone.
    #[cfg(feature = "group")]
    pub fn tells_groups(&self) -> bool {
        match self {
            Self::Filter { groups, .. } => groups.is_some(),
            Self::InterestEnds { groups, .. } => groups.is_some(),
            Self::EntityGone { groups, .. } => groups.is_some(),
            Self::Unnamed => false,
            _ => true,
        }
    }
}

#[cfg(test)]
mod tests;

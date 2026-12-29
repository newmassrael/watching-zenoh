// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! A peer's key declarations taken into its alias table: the two forms a `Declare` comes in, owned
//! and lent where its frame lies, and the writes of the table that only they make. The module is
//! built where one of the two forms is.

use super::{PeerNaming, SubscriberPeer};
use crate::bounded::{KeyMaker, KeyUnkept, Storage};
use crate::id_map::{KeyText, PeerAliasRow, PeerIds};
#[cfg(feature = "alloc")]
use crate::transport_profile::owned::DeclareOwnedVariant;
#[cfg(feature = "alloc")]
use crate::wireexpr_resolve::resolve_declared_keyexpr_into_over;
use crate::wireexpr_resolve::KeyexprOut;

/// The key `literal` a peer declared under an id as its alias row keeps it, or why it is not kept:
/// held to `quota`, the session's `MAX_KEYEXPR_BYTES`, as every key is, but on a policy whose rows
/// are their own bound to what `quota` admits of a peer's key and the policy keeps of one
/// ([`KeyMaker::peer_key`]).
#[inline]
fn alias_text<P: Storage>(
    keys: &P::Keys,
    literal: &str,
    quota: crate::limits::MaxKeyexprBytesHeld,
) -> Result<KeyText<P>, KeyUnkept> {
    if !quota.admits_peer_key_in::<P>(literal.len()) {
        return Err(KeyUnkept::TooLong);
    }
    keys.peer_key(literal)
}

impl<P: Storage> SubscriberPeer<P> {
    /// R121d — absorb a `Declare` envelope's inner body so the
    /// peer mapping table tracks the peer's locally-declared
    /// keyexpr aliases. Only `DeclKexpr` and `UndeclKexpr` are
    /// processed; the other Declare sub-variants are routed to
    /// their dedicated registries elsewhere in the runtime and
    /// must not mutate the keyexpr table.
    ///
    /// R218 — every `DeclareVariant` arm is matched explicitly so
    /// that adding a new arm in the upstream codec catalog
    /// surfaces as a compile error here rather than a silent
    /// miss. The intentional no-op arms cite the dedicated
    /// registry that owns each Declare sub-type.
    ///
    /// S9a — a `DeclKexpr` for a NEW id with the alias table full, or at the quota
    /// its creator stated ([`Self::limit_aliases_to`]), is REFUSED and
    /// counted ([`Self::alias_refusals`]), never grown for: the alias is not
    /// recorded, and a later message that names it resolves to nothing and is
    /// dropped, which is what any message naming an id the peer never declared
    /// has always been. A peer that re-declares an id it holds is replacing, and
    /// needs no room.
    #[cfg(feature = "alloc")]
    pub(crate) fn absorb_declare<O: Storage>(
        &mut self,
        keys: &P::Keys,
        body: &DeclareOwnedVariant,
        own: Option<&crate::wireexpr_resolve::OwnSpace<'_, O>>,
        out: KeyexprOut<'_>,
    ) {
        match body {
            DeclareOwnedVariant::CodecZenohDeclKexpr(d) => {
                // Resolve the declared keyexpr to a literal string,
                // following the same composition rule as Push
                // resolution (id==0 → suffix verbatim; id!=0 →
                // table[id] + suffix). If the inner reference is
                // unresolvable we skip — recording a partial entry
                // would later mis-fire subscriber matches.
                // R311y739 — the INNER reference resolves against both spaces
                // (the peer may alias an id it learned from us), while the
                // BINDING `d.id -> literal` goes into the peer's space and only
                // there: `d.id` is a number the PEER minted. Bound to a `let`
                // before the insert so the immutable spaces borrow ends first.
                //
                // R2385 — through `resolve_declared_keyexpr`, not
                // `resolve_wireexpr_in`. Both spaces were already reachable
                // here, but the ARM decided which one was read, and on
                // `D_KEXPR` the arm is a decoder constant rather than a wire
                // bit: bit 6 of that header is Reserved, so wz pinned the
                // `WireexprLocal` (peer's-space) arm and a zenoh peer's scope —
                // which names an id WE declared — resolved to nothing.
                //
                // S9a — resolved into `out` and bound from it, so
                // the fixed backing does the whole absorb without the heap.
                let literal = match resolve_declared_keyexpr_into_over(
                    &d.keyexpr.body,
                    self.naming.spaces(keys),
                    own,
                    out,
                ) {
                    Ok(Some(literal)) => literal,
                    // Unresolvable, or too long for the table's text.
                    Ok(None) | Err(_) => return,
                };
                // Past the quota or a row's text the alias is dropped; with no room where the rows
                // keep their keys it is dropped and counted with the alias table's refusals, as
                // zenoh-pico drops one its heap cannot hold.
                let text = match alias_text::<P>(keys, literal, self.naming.key_quota) {
                    Ok(text) => text,
                    Err(crate::bounded::KeyUnkept::TooLong) => return,
                    Err(crate::bounded::KeyUnkept::NoRoom) => {
                        self.naming.count_alias_refused(keys);
                        return;
                    }
                };
                // A refusal, for want of room or past the quota, is counted by the
                // table itself; the declaration that did not fit is dropped here, with
                // the peer none the wiser.
                self.naming.bind_alias(
                    keys,
                    crate::wire_id::declared_peer_key(d.id),
                    crate::id_map::AliasRow::new(text),
                );
            }
            DeclareOwnedVariant::CodecZenohUndeclKexpr(u) => {
                self.naming
                    .unbind_alias(keys, crate::wire_id::declared_peer_key(u.id));
            }
            // DeclSubscriber / UndeclSubscriber are observed by
            // `crate::declare::subscriber::DeclSubscriberRegistry`
            // so the runtime can fire user callbacks on peer
            // subscriber lifecycle — not a keyexpr-table concern.
            DeclareOwnedVariant::CodecZenohDeclSubscriber(_)
            | DeclareOwnedVariant::CodecZenohUndeclSubscriber(_) => {}
            // DeclQueryable / UndeclQueryable are observed by
            // `crate::declare::queryable::QueryableRegistry` so
            // the runtime can fire user callbacks on peer
            // queryable lifecycle — not a keyexpr-table concern.
            DeclareOwnedVariant::CodecZenohDeclQueryable(_)
            | DeclareOwnedVariant::CodecZenohUndeclQueryable(_) => {}
            // DeclToken / UndeclToken are observed by
            // `crate::declare::liveliness::TokenRegistry` for the
            // peer liveliness layer — not a keyexpr-table concern.
            DeclareOwnedVariant::CodecZenohDeclToken(_)
            | DeclareOwnedVariant::CodecZenohUndeclToken(_) => {}
            // DeclFinal is the terminator marker zenoh emits after
            // an initial declaration burst. No side effects in
            // this registry — the runtime's session glue tracks
            // the marker separately if it cares about burst
            // completion.
            DeclareOwnedVariant::CodecZenohDeclFinal(_) => {}
            // Default arm preserves an unknown wire tag for
            // forward compatibility (codegen generates this for
            // every variant-dispatch enum). The peer keyexpr
            // table is by definition not affected by an unknown
            // Declare sub-type.
            DeclareOwnedVariant::Default { .. } => {}
        }
    }

    /// [`Self::absorb_declare`] for a `Declare` the in-place receive path lends
    /// ([`IterationEvent::InPlace`](crate::driver_loop::IterationEvent::InPlace)): the same two arms by the same rules, over the
    /// declaration as it is decoded where its frame lies. The keyexpr a `DeclKexpr`
    /// declares is resolved by the one rule both forms share
    /// ([`crate::wireexpr_resolve::resolve_declared_keyexpr_view`]), into
    /// `out`, so the slot profile absorbs an alias without the heap and
    /// without the owned `DeclareOwned` it could not build. Every other arm is
    /// another registry's, as in the owned form. The alias is bound and unbound under
    /// `sender`, the sender of the declaration ([`crate::wire_id::sender_peer_key`]): 0 for the
    /// one peer of a link. `own` lends our own space, asked for a key declared under an id alone.
    ///
    /// Whether the table refused the alias: its rows, the pool its peers share, the quota or the
    /// keys' arena had no room for it, or its key is longer than one the table keeps.
    #[cfg(wz_lent_records)]
    pub(crate) fn absorb_declare_view<'o, O: Storage + 'o>(
        &mut self,
        keys: &P::Keys,
        body: &wz_codecs::declare::DeclareViewVariant<'_>,
        own: impl FnOnce() -> Option<crate::wireexpr_resolve::OwnSpace<'o, O>>,
        sender: u64,
        out: KeyexprOut<'_>,
    ) -> bool {
        use wz_codecs::declare::DeclareViewVariant as DeclareVariant;
        match body {
            DeclareVariant::CodecZenohDeclKexpr(d) => {
                let key = crate::wire_id::declared_sender_peer_key(sender, d.id);
                // One a group's member declared past those it may hold is refused as one the
                // table has no room for is.
                #[cfg(all(
                    feature = "session-multicast",
                    feature = "alloc",
                    feature = "codec-frame",
                    feature = "codec-join",
                    feature = "codec-close",
                ))]
                if crate::multicast_member_scope::past_member_keyexprs(key, || self.alias_ids(keys))
                {
                    core::hint::cold_path();
                    self.naming.count_alias_refused(keys);
                    return true;
                }
                // Most keys are declared whole, and read no space.
                let resolved = match crate::wireexpr_resolve::spelt_out(&d.keyexpr.body) {
                    Some(whole) => Ok(whole),
                    None => {
                        core::hint::cold_path();
                        crate::wireexpr_resolve::resolve_declared_keyexpr_viewed_over(
                            &d.keyexpr.body,
                            self.naming.spaces(keys).from_sender(sender),
                            own().as_ref(),
                            out,
                        )
                    }
                };
                let literal = match resolved {
                    Ok(Some(literal)) => literal,
                    // Declared under an id that names no key.
                    Ok(None) => {
                        core::hint::cold_path();
                        return false;
                    }
                    // Too long for the table's text.
                    Err(_) => {
                        core::hint::cold_path();
                        return true;
                    }
                };
                // Past the quota or a row's text the alias is dropped; with no room where the rows
                // keep their keys it is dropped and counted with the alias table's refusals, as
                // zenoh-pico drops one its heap cannot hold.
                let text = match alias_text::<P>(keys, literal, self.naming.key_quota) {
                    Ok(text) => text,
                    Err(crate::bounded::KeyUnkept::TooLong) => return true,
                    Err(crate::bounded::KeyUnkept::NoRoom) => {
                        core::hint::cold_path();
                        self.naming.count_alias_refused(keys);
                        return true;
                    }
                };
                // A refusal is counted by the table itself, as for the owned form.
                return !self
                    .naming
                    .bind_alias(keys, key, crate::id_map::AliasRow::new(text));
            }
            DeclareVariant::CodecZenohUndeclKexpr(u) => {
                self.naming
                    .unbind_alias(keys, crate::wire_id::declared_sender_peer_key(sender, u.id));
            }
            // The other arms are the dedicated registries', as in the owned form.
            DeclareVariant::CodecZenohDeclSubscriber(_)
            | DeclareVariant::CodecZenohUndeclSubscriber(_)
            | DeclareVariant::CodecZenohDeclQueryable(_)
            | DeclareVariant::CodecZenohUndeclQueryable(_)
            | DeclareVariant::CodecZenohDeclToken(_)
            | DeclareVariant::CodecZenohUndeclToken(_)
            | DeclareVariant::CodecZenohDeclFinal(_)
            | DeclareVariant::Default { .. } => {}
        }
        false
    }

    /// Bind each alias of the sender `from` under the sender `to` too, until one finds no room.
    #[cfg(all(
        feature = "session-multicast",
        feature = "alloc",
        feature = "codec-declare",
        feature = "codec-frame",
        feature = "codec-join",
        feature = "codec-close",
        feature = "storage-profile"
    ))]
    #[cold]
    pub(crate) fn share_aliases(&mut self, keys: &P::Keys, from: u64, to: u64) {
        use crate::id_map::IdRead;
        use crate::wire_id::sender_entity_id;
        let end = sender_entity_id(from, u32::MAX.into());
        let mut next = sender_entity_id(from, 0);
        while let Some(id) = self.least_alias(keys, next..=end) {
            next = id.saturating_add(1);
            let row = self.naming.aliases_ref(keys).find(id);
            let text = row.map(|row| alias_text::<P>(keys, row.key(), self.naming.key_quota));
            let Some(Ok(text)) = text else { return };
            let row = crate::id_map::AliasRow::new(text);
            if !self.naming.bind_alias(keys, sender_entity_id(to, id), row) {
                return;
            }
        }
    }
}

impl<P: Storage> PeerNaming<P> {
    /// Bind the peer's alias `id` to `row`, the table lent the side's keys for this bind alone.
    /// Past the alias quota or the table's room it is refused and counted by the table; a group's
    /// table holds the rows reserved for its members whatever one peer's quota and room. Whether
    /// the id names the row.
    fn bind_alias(&mut self, keys: &P::Keys, id: u64, row: PeerAliasRow<P>) -> bool {
        self.names_changed();
        let quota = self.alias_quota;
        #[cfg(feature = "carries-multicast-declarations")]
        if self.members_aliases != 0 {
            core::hint::cold_path();
            let rows = usize::from(self.members_aliases);
            // SAFETY: as `aliases_ref`'s.
            let mut aliases = unsafe {
                <crate::id_map::PeerAliases<P> as PeerIds<PeerAliasRow<P>, P::Keys>>::lend(
                    &mut self.aliases,
                    keys,
                    crate::row_pool::PeerSlot::Aliases,
                )
            };
            return crate::id_map::IdMap::bind_reserved(
                &mut aliases,
                id,
                row,
                |count| quota.admits(count),
                rows,
            )
            .is_ok();
        }
        // SAFETY: as `aliases_ref`'s.
        let bound = unsafe {
            PeerIds::bind_lent(
                &mut self.aliases,
                keys,
                crate::row_pool::PeerSlot::Aliases,
                id,
                row,
                |count| quota.admits_in::<P>(count),
            )
        };
        bound.is_ok()
    }

    /// Unbind the peer's alias `id`, the table lent the side's keys for this alone.
    fn unbind_alias(&mut self, keys: &P::Keys, id: u64) {
        self.names_changed();
        // SAFETY: as `aliases_ref`'s.
        let _ = unsafe {
            PeerIds::<PeerAliasRow<P>, P::Keys>::unbind_lent(
                &mut self.aliases,
                keys,
                crate::row_pool::PeerSlot::Aliases,
                id,
            )
        };
    }

    /// Count an alias refused before it reached the table, with what the table refuses.
    fn count_alias_refused(&mut self, keys: &P::Keys) {
        self.names_changed();
        // SAFETY: as `aliases_ref`'s.
        unsafe {
            PeerIds::<PeerAliasRow<P>, P::Keys>::count_refused_lent(
                &mut self.aliases,
                keys,
                crate::row_pool::PeerSlot::Aliases,
            );
        }
    }
}

#[cfg(all(test, feature = "alloc"))]
mod tests {
    use super::{alias_text, SubscriberPeer};
    use crate::bounded::{InlineKeys, KeyUnkept, Static};
    use crate::caps::{MAX_KEYEXPR_BYTES, PEER_KEYEXPR_BYTES};
    use crate::limit_binding::Quota;
    use crate::limits::SessionLimits;
    use wz_codecs::lent::{
        DeclKexpr, DeclareVariant, UndeclKexpr, Wireexpr, WireexprLocal, WireexprVariant,
    };

    /// Take `body`, as a peer's `Declare` carries it, into the side's alias table.
    fn absorb(
        peer: &mut SubscriberPeer<crate::bounded::Profile>,
        keys: &InlineKeys,
        body: DeclareVariant<'_>,
    ) {
        let body = body
            .try_into_owned_in::<crate::transport_profile::TransportStorage>()
            .unwrap();
        peer.absorb_declare(
            keys,
            &body,
            None::<&crate::wireexpr_resolve::OwnSpace<'_, crate::bounded::Static>>,
            (&mut crate::wireexpr_resolve::KeyexprBuf::new()).into(),
        );
    }

    /// The declaration of `id` as the whole key `key`.
    fn declared(id: u64, key: &str) -> DeclareVariant<'_> {
        DeclareVariant::CodecZenohDeclKexpr(DeclKexpr {
            id,
            keyexpr: Wireexpr {
                body: WireexprVariant::WireexprLocal(WireexprLocal {
                    id: 0,
                    suffix_len: Some(key.len() as u64).into(),
                    suffix: Some(sce_forge_runtime::codec::Text::try_from(key).unwrap()).into(),
                }),
            },
            ..Default::default()
        })
    }

    /// A peer's key is kept as long as its policy keeps one: the rows that hold a key's text
    /// themselves end at `MAX_KEYEXPR_BYTES` whatever is asked of them, and a policy of no capacity is
    /// held to the session's quota. Turned red by a longer bound asked of rows that have none.
    #[test]
    fn a_peers_key_past_an_inline_row_is_too_long() {
        let held = SessionLimits::defaults().max_keyexpr_bytes_held();
        let fits = "k".repeat(MAX_KEYEXPR_BYTES);
        let kept = alias_text::<Static>(&InlineKeys, &fits, held).expect("a key of the row");
        assert_eq!(kept.as_str(), fits);
        for len in [
            MAX_KEYEXPR_BYTES + 1,
            PEER_KEYEXPR_BYTES,
            PEER_KEYEXPR_BYTES + 1,
        ] {
            if len == MAX_KEYEXPR_BYTES {
                continue;
            }
            assert_eq!(
                alias_text::<Static>(&InlineKeys, &"k".repeat(len), held).err(),
                Some(KeyUnkept::TooLong),
                "{len}"
            );
        }
    }

    /// A session that stated a bound under the build's holds the keys its peers declare to it: the
    /// longer one of a peer's is a session's that states none. Turned red by a bound of a peer's key
    /// that reads no quota.
    #[test]
    fn a_peers_key_is_held_to_the_quota_the_session_stated() {
        let mut limits = SessionLimits::defaults();
        // A build whose domain is one value states no lower quota.
        if limits.select_max_keyexpr_bytes(Quota::at_most(8)).is_err() {
            return;
        }
        let held = limits.max_keyexpr_bytes_held();
        assert!(alias_text::<Static>(&InlineKeys, "demo/abc", held).is_ok());
        assert_eq!(
            alias_text::<Static>(&InlineKeys, "demo/abcd", held).err(),
            Some(KeyUnkept::TooLong)
        );
    }

    /// A peer's alias is bound by its declaration, replaced by another of the same id and gone
    /// with its undeclaration, which touches no other. Turned red by a write of the table that
    /// lands on another row or leaves one behind.
    #[test]
    fn a_peers_alias_is_bound_replaced_and_unbound_in_its_table() {
        let keys = InlineKeys;
        let mut peer = SubscriberPeer::new();
        absorb(&mut peer, &keys, declared(7, "home/a"));
        absorb(&mut peer, &keys, declared(8, "home/b"));
        absorb(&mut peer, &keys, declared(7, "home/c"));
        assert_eq!(peer.alias_count(&keys), 2, "a redeclared id takes no row");
        assert_eq!(
            peer.resolve_inbound_mapping(&keys, 7).as_deref(),
            Some("home/c")
        );
        absorb(
            &mut peer,
            &keys,
            DeclareVariant::CodecZenohUndeclKexpr(UndeclKexpr {
                id: 7,
                ..Default::default()
            }),
        );
        assert_eq!(peer.alias_count(&keys), 1);
        assert_eq!(peer.resolve_inbound_mapping(&keys, 7), None);
        assert_eq!(
            peer.resolve_inbound_mapping(&keys, 8).as_deref(),
            Some("home/b")
        );
    }
}

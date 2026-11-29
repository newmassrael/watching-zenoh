// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! What a reader of an extension chain asks of one entry, and the two kinds of
//! entry that can be asked.
//!
//! R3044 -- a Query's chain no longer holds the generic `ExtEntry` the rest of
//! the tree's chains hold. Upstream reads the ZBuf extension a Query carries its
//! value in differently after a shared-memory marker (`query_value_zbuf.scxml`),
//! and nothing inside one entry can know what came before it, so the Query's
//! chain has an entry of its own whose ZBuf arm takes that as an input
//! (`query_ext_entry.scxml`). The helpers that read the attachment, the source
//! info and the value of a message do not care which of the two it is, and they
//! are shared with the Put, the Push and the Reply, so they ask this trait and
//! not either type.
//!
//! The trait asks four things, which is everything those helpers used: the
//! entry's header, its identifier, its encoding, and the bytes of a ZBuf body that is a plain
//! run of bytes. A ZBuf body that is a list of slices is not that, and says so by
//! answering `None`: a helper that wants the plain bytes of a value must not be
//! handed the descriptor of a shared-memory buffer as though it were them.

use wz_codecs::ext_entry::{ExtEntryOwned, ExtEntryOwnedVariant, ExtEntryStorage};

/// An entry of an extension chain, as a reader of the chain sees it.
pub trait ExtEntryView {
    /// The extension's header byte, the chain flag included.
    fn header(&self) -> u8;

    /// The extension's identifier: the low four bits of its header.
    ///
    /// This is the id COLUMN, not what tells one extension from another: two
    /// extensions may share it and differ in the mandatory bit or the encoding.
    /// A reader that picks an extension out of a chain asks [`Self::eid`].
    fn ext_id(&self) -> u8;

    /// The extension's identity: its header without the chain flag, which is
    /// upstream's `iext::eid` and is what upstream matches a received extension
    /// by ([`crate::ext_header::ext_eid`]). Compare it against an identity
    /// constant ([`crate::ext_header::body_eid`]), never against a bare id.
    fn eid(&self) -> u8 {
        crate::ext_header::ext_eid(self.header())
    }

    /// The encoding of the extension's body: bits 5 and 6 of its header (0 unit,
    /// 1 z64, 2 ZBuf).
    fn enc(&self) -> u8;

    /// The bytes of a ZBuf-encoded entry whose body is a plain run of bytes.
    /// `None` for any other entry, and for a ZBuf body that is a list of slices.
    fn plain_zbuf(&self) -> Option<&[u8]>;

    /// The value of a z64-encoded entry, `None` for any other entry. What the
    /// QoS reader of a received chain needs (`crate::sample::extract_qos_in`),
    /// on the owned chain and on one read where its frame lies alike.
    fn zint(&self) -> Option<u64>;
}

/// The entry of `extensions` a reader reads for the extension whose identity is `eid`: the LAST
/// entry of that identity, or `None` for a chain that carries none.
///
/// The one rule by which a reader picks an extension out of a received chain, whatever message
/// carries the chain. Upstream tells a received extension apart by its identity
/// (`commons/zenoh-codec/src/zenoh/put.rs` @ `Ok(match iext::eid(ext) {`), never by the id field
/// an extension that differs in the mandatory bit or the encoding shares with it, and every
/// decoder of zenoh 1.10.2 that reads an extension ASSIGNS the entry the extension's arm meets,
/// so a later entry of an identity replaces an earlier one and a repeated extension is read by
/// its last entry. No decoder refuses a repeat and none keeps the first:
///
/// - the establishment messages (`commons/zenoh-codec/src/transport/init.rs` @
///   `ext_auth = Some(a);`), and the Join, Frame and Fragment
///   (`commons/zenoh-codec/src/transport/join.rs` @ `ext_qos = Some(q);`,
///   `commons/zenoh-codec/src/transport/frame.rs` @ `ext_qos = q;`);
/// - the network messages: the Push (`commons/zenoh-codec/src/network/push.rs` @
///   `ext_nodeid = nid;`), the Request (`commons/zenoh-codec/src/network/request.rs` @
///   `ext_target = rt;`), the Response and the ResponseFinal
///   (`commons/zenoh-codec/src/network/response.rs` @ `ext_respid = Some(t);`), the Declare and
///   its bodies (`commons/zenoh-codec/src/network/declare.rs` @ `ext_wire_expr = we;`), the
///   Interest (`commons/zenoh-codec/src/network/interest.rs` @ `ext_tstamp = Some(t);`) and the
///   OAM (`commons/zenoh-codec/src/network/oam.rs` @ `ext_qos = q;`);
/// - the bodies they carry: the Put (`commons/zenoh-codec/src/zenoh/put.rs` @
///   `*ext_attachment = Some(a);`), the Del (`commons/zenoh-codec/src/zenoh/del.rs` @
///   `ext_sinfo = Some(s);`), the Query (`commons/zenoh-codec/src/zenoh/query.rs` @
///   `ext_body = Some(s);`) and the Err (`commons/zenoh-codec/src/zenoh/err.rs` @
///   `ext_shm = Some(s);`).
///
/// A `session-slot` build keeps the last entry of a handshake extension alone
/// (`crate::ext_chain::RECEIVED_EXT_KINDS`); every other chain is held or walked whole and read
/// here.
pub fn last_by_eid<E: ExtEntryView>(extensions: &[E], eid: u8) -> Option<&E> {
    extensions.get(last_index_by_eid(extensions, eid)?)
}

/// Where in `extensions` the entry [`last_by_eid`] reads stands: for a reader that goes on to
/// edit the chain at that entry (a forwarder re-expressing a Query's value), so the entry it
/// edits is the entry a reader reads.
pub fn last_index_by_eid<E: ExtEntryView>(extensions: &[E], eid: u8) -> Option<usize> {
    extensions.iter().rposition(|ext| ext.eid() == eid)
}

/// A reference to an entry answers as the entry does, so that a reader written over the entries a
/// chain YIELDS (`impl IntoIterator<Item: ExtEntryView>`) is the same reader for a slice
/// (`slice.iter()` yields references) and for a chain read where its frame lies (a
/// [`ListView`](sce_forge_runtime::view::ListView) yields entries by value).
impl<T: ExtEntryView + ?Sized> ExtEntryView for &T {
    fn header(&self) -> u8 {
        (**self).header()
    }

    fn ext_id(&self) -> u8 {
        (**self).ext_id()
    }

    fn enc(&self) -> u8 {
        (**self).enc()
    }

    fn plain_zbuf(&self) -> Option<&[u8]> {
        (**self).plain_zbuf()
    }

    fn zint(&self) -> Option<u64> {
        (**self).zint()
    }
}

/// An entry whose plain ZBuf bytes outlive the value that answers for them: [`ExtEntryView::plain_zbuf`]
/// borrows from the entry it is asked of, which is no use to a reader that is handed entries one at a
/// time and must give back bytes that stay where they lie (the attachment and the value of a Query
/// read in place). `'c` is how long the bytes live: the slice a reference came from, or the frame a
/// view was read from.
pub trait ExtEntryBytes<'c>: ExtEntryView {
    /// [`ExtEntryView::plain_zbuf`], for as long as `'c`.
    fn plain_zbuf_in(&self) -> Option<&'c [u8]>;
}

impl<'c, T: ExtEntryView + ?Sized> ExtEntryBytes<'c> for &'c T {
    fn plain_zbuf_in(&self) -> Option<&'c [u8]> {
        // `self` is a `&&'c T`; the inner reference is `Copy` and outlives this call.
        let entry: &'c T = self;
        entry.plain_zbuf()
    }
}

/// The entries of an optional chain a record carries where its frame lies, in order, each decoded as
/// the walk reaches it: nothing for a record with no chain. What the readers written over the
/// entries a chain yields are handed, in place of the slice a held chain would give them.
///
/// `W` is the list's walk marker (`ExtEntryWalk` for an extension chain), which says how an entry is
/// read and names the entry view it yields.
pub fn walked<
    'a,
    W: sce_forge_runtime::codec::ListWalk<K> + 'a,
    const K: usize,
    const MAX: usize,
    const MIN: usize,
>(
    chain: Option<
        &sce_forge_runtime::codec::Bounded<sce_forge_runtime::codec::ListView<'a, W, K>, MAX, MIN>,
    >,
) -> impl Iterator<Item = W::Entry<'a>> + 'a {
    Walked(chain.map(|list| list.inner().iter()))
}

/// [`walked`] over a walk of a chain already begun, or none: a chain a record carries other than
/// as a list of its own (what follows the marker of a Put whose payload is sliced, or the whole
/// chain of one whose payload is inline) is walked by the same one step.
pub fn walked_from<I: Iterator>(walk: Option<I>) -> impl Iterator<Item = I::Item> {
    Walked(walk)
}

/// The walk [`walked`] and [`walked_from`] answer: the chain's own walk, or none. A step is the
/// chain's step, where a flattened option would carry the bookkeeping of a front and a back walk
/// into every one of the walks a build compiles, and be three walks long wherever it is moved.
struct Walked<I>(Option<I>);

impl<I: Iterator> Iterator for Walked<I> {
    type Item = I::Item;

    fn next(&mut self) -> Option<Self::Item> {
        self.0.as_mut()?.next()
    }

    fn size_hint(&self) -> (usize, Option<usize>) {
        self.0.as_ref().map_or((0, Some(0)), Iterator::size_hint)
    }
}

/// A walk of a received chain's entries handed to a reader as a trait object: its one step.
/// What a reader that serves the walks of several documents takes, so it is compiled once and the
/// object's table holds the step alone, not the provided methods an `Iterator` object's table
/// carries for each walk.
pub trait EntryWalk<'a> {
    /// The next entry, or `None` at the end of the chain.
    fn next_entry(&mut self) -> Option<wz_codecs::ext_entry::ExtEntryView<'a>>;
}

impl<'a, I: Iterator<Item = wz_codecs::ext_entry::ExtEntryView<'a>>> EntryWalk<'a> for I {
    fn next_entry(&mut self) -> Option<wz_codecs::ext_entry::ExtEntryView<'a>> {
        self.next()
    }
}

/// [`last_by_eid`] over the entries a chain yields, by reference (a held chain) or by value (a
/// chain walked where its frame lies): the last whose identity is `eid`. The walk goes to the
/// chain's end, since an entry after the one found may supersede it.
pub fn last_by_eid_in<T: ExtEntryView>(
    extensions: impl IntoIterator<Item = T>,
    eid: u8,
) -> Option<T> {
    let [found] = last_of_each_in(extensions, [eid]);
    found
}

/// [`last_by_eid_in`] for several identities in ONE walk of the chain: for each of `eids`, the
/// entry that call would answer. A chain walked where its frame lies decodes every entry again at
/// every walk, so a reader that wants several extensions of one chain asks once. The identities
/// are distinct; an entry fills the place of the first of `eids` it matches.
pub fn last_of_each_in<T: ExtEntryView, const N: usize>(
    extensions: impl IntoIterator<Item = T>,
    eids: [u8; N],
) -> [Option<T>; N] {
    let mut found: [Option<T>; N] = core::array::from_fn(|_| None);
    for ext in extensions {
        let eid = ext.eid();
        if let Some(place) = eids
            .iter()
            .position(|want| *want == eid)
            .and_then(|at| found.get_mut(at))
        {
            // A later entry of an identity supersedes the one before it, as upstream's decoders
            // assign each entry they meet ([`last_by_eid`]).
            *place = Some(ext);
        }
    }
    found
}

/// The entry at any storage profile: owned, or as it is decoded where its frame lies
/// (`ExtEntry<'_>`, the same type on the lent profile), which the receive path that
/// dispatches a record without copying it (`drive::dispatch_datagram`) reads the chains of a
/// record through. A ZBuf body on the lent profile is the frame's own bytes.
impl<S: ExtEntryStorage> ExtEntryView for ExtEntryOwned<S> {
    fn header(&self) -> u8 {
        self.header
    }

    fn ext_id(&self) -> u8 {
        ExtEntryOwned::ext_id(self)
    }

    fn enc(&self) -> u8 {
        ExtEntryOwned::enc(self)
    }

    fn plain_zbuf(&self) -> Option<&[u8]> {
        match &self.body {
            ExtEntryOwnedVariant::CodecZenohExtZbuf(z) => Some(z.value.as_bytes().into_inner()),
            _ => None,
        }
    }

    fn zint(&self) -> Option<u64> {
        match &self.body {
            ExtEntryOwnedVariant::CodecZenohExtZint(z) => Some(z.value),
            _ => None,
        }
    }
}

/// The entry of a chain that is not held but WALKED (`wz_codecs::ext_entry::ExtEntryView`, the
/// codec's view of an entry: this trait's name and that type's coincide, the type is spelled in
/// full here for that reason). It answers every question as the entry it was read as does.
impl ExtEntryView for wz_codecs::ext_entry::ExtEntryView<'_> {
    fn header(&self) -> u8 {
        self.header
    }

    fn ext_id(&self) -> u8 {
        wz_codecs::ext_entry::ExtEntryView::ext_id(self)
    }

    fn enc(&self) -> u8 {
        wz_codecs::ext_entry::ExtEntryView::enc(self)
    }

    fn plain_zbuf(&self) -> Option<&[u8]> {
        use wz_codecs::ext_entry::ExtEntryViewVariant;
        match &self.body {
            ExtEntryViewVariant::CodecZenohExtZbuf(z) => Some(z.value.into_inner()),
            _ => None,
        }
    }

    fn zint(&self) -> Option<u64> {
        use wz_codecs::ext_entry::ExtEntryViewVariant;
        match &self.body {
            ExtEntryViewVariant::CodecZenohExtZint(z) => Some(z.value),
            _ => None,
        }
    }
}

impl<'a> ExtEntryBytes<'a> for wz_codecs::ext_entry::ExtEntryView<'a> {
    fn plain_zbuf_in(&self) -> Option<&'a [u8]> {
        use wz_codecs::ext_entry::ExtEntryViewVariant;
        match &self.body {
            ExtEntryViewVariant::CodecZenohExtZbuf(z) => Some(z.value.into_inner()),
            _ => None,
        }
    }
}

#[cfg(feature = "codec-request")]
mod query {
    use super::{
        ExtEntryBytes, ExtEntryOwned, ExtEntryOwnedVariant, ExtEntryStorage, ExtEntryView,
    };
    use sce_forge_runtime::codec::{HoldsBytes, UnknownTag};
    use wz_codecs::ext_zbuf::ExtZbufValueField;
    use wz_codecs::query_ext_entry::{
        QueryExtEntryOwned, QueryExtEntryOwnedVariant, QueryExtEntryStorage,
        QueryExtEntryUnknownTag,
    };
    use wz_codecs::query_value_zbuf::{
        QueryValueZbufAfterShm, QueryValueZbufOwned, QueryValueZbufValueField,
    };

    /// A Query's entry at any storage profile, the lent one included
    /// (`QueryExtEntry<'_>`), which the receive path that dispatches a Request
    /// without copying it reads the Query's chain through.
    impl<S: QueryExtEntryStorage> ExtEntryView for QueryExtEntryOwned<S> {
        fn header(&self) -> u8 {
            self.header
        }

        fn ext_id(&self) -> u8 {
            QueryExtEntryOwned::ext_id(self)
        }

        fn enc(&self) -> u8 {
            QueryExtEntryOwned::enc(self)
        }

        fn plain_zbuf(&self) -> Option<&[u8]> {
            match &self.body {
                // `value` is on the plain shape only: the sliced shape has an
                // encoding and a list of slices instead.
                QueryExtEntryOwnedVariant::CodecZenohQueryValueZbuf(z) => match &z.after_shm {
                    QueryValueZbufAfterShm::NotAfterShm { value } => {
                        Some(value.as_bytes().into_inner())
                    }
                    QueryValueZbufAfterShm::AfterShm { .. } => None,
                },
                _ => None,
            }
        }

        fn zint(&self) -> Option<u64> {
            match &self.body {
                QueryExtEntryOwnedVariant::CodecZenohExtZint(z) => Some(z.value),
                _ => None,
            }
        }
    }

    /// A Query's entry as the walk of a chain yields it (`QueryExtEntryView`): the Query's chain read
    /// where its frame lies and not held. The same answers as the entry it was read as.
    impl ExtEntryView for wz_codecs::query_ext_entry::QueryExtEntryView<'_> {
        fn header(&self) -> u8 {
            self.header
        }

        fn ext_id(&self) -> u8 {
            wz_codecs::query_ext_entry::QueryExtEntryView::ext_id(self)
        }

        fn enc(&self) -> u8 {
            wz_codecs::query_ext_entry::QueryExtEntryView::enc(self)
        }

        fn plain_zbuf(&self) -> Option<&[u8]> {
            use wz_codecs::query_ext_entry::QueryExtEntryViewVariant;
            match &self.body {
                // As on the owned entry: only the plain shape has `value`.
                QueryExtEntryViewVariant::CodecZenohQueryValueZbuf(z) => match &z.after_shm {
                    QueryValueZbufAfterShm::NotAfterShm { value } => Some(value.into_inner()),
                    QueryValueZbufAfterShm::AfterShm { .. } => None,
                },
                _ => None,
            }
        }

        fn zint(&self) -> Option<u64> {
            use wz_codecs::query_ext_entry::QueryExtEntryViewVariant;
            match &self.body {
                QueryExtEntryViewVariant::CodecZenohExtZint(z) => Some(z.value),
                _ => None,
            }
        }
    }

    impl<'a> ExtEntryBytes<'a> for wz_codecs::query_ext_entry::QueryExtEntryView<'a> {
        fn plain_zbuf_in(&self) -> Option<&'a [u8]> {
            use wz_codecs::query_ext_entry::QueryExtEntryViewVariant;
            match &self.body {
                QueryExtEntryViewVariant::CodecZenohQueryValueZbuf(z) => match &z.after_shm {
                    QueryValueZbufAfterShm::NotAfterShm { value } => Some(value.into_inner()),
                    QueryValueZbufAfterShm::AfterShm { .. } => None,
                },
                _ => None,
            }
        }
    }

    /// How many payload bytes the VALUE of a Query carries, as upstream counts
    /// them (`commons/zenoh-protocol/src/network/request.rs` @
    /// `q.ext_body.as_ref().map_or(0, |b| b.payload.len())`), and `0` for a
    /// Query that has none: the bytes after the encoding when the value is a
    /// plain run of bytes, and the length of the buffer each slice names when it
    /// is a list of slices, which is how a sliced Put's payload is counted
    /// ([`crate::put_payload::slices_len`]). The statistics and the low-pass
    /// size limit both ask this, so a value in shared memory is as large to one
    /// as to the other.
    #[cfg(feature = "alloc")]
    pub fn query_value_payload_len<S: QueryExtEntryStorage>(
        extensions: &[QueryExtEntryOwned<S>],
    ) -> usize {
        use sce_forge_runtime::codec::SceList;
        super::last_by_eid(extensions, crate::ext_header::body_eid::QUERY_VALUE).map_or(0, |ext| {
            match &ext.body {
                QueryExtEntryOwnedVariant::CodecZenohQueryValueZbuf(z) => match &z.after_shm {
                    QueryValueZbufAfterShm::NotAfterShm { value } => {
                        crate::encoding::split_value_body(value.as_bytes().into_inner())
                            .map_or(0, |(_, payload)| payload.len())
                    }
                    QueryValueZbufAfterShm::AfterShm { slices, .. } => {
                        crate::put_payload::slices_len(SceList::as_slice(slices.inner()))
                    }
                },
                _ => 0,
            }
        })
    }

    /// [`query_value_payload_len`] for a Query read as its view, where its frame lies: the bytes
    /// after the encoding of a plain value, or the buffers its slices name.
    #[cfg(feature = "alloc")]
    pub fn query_view_value_len(query: &wz_codecs::query::QueryView<'_>) -> usize {
        use wz_codecs::query_ext_entry::QueryExtEntryViewVariant;
        super::last_by_eid_in(
            super::walked(query.extensions.as_deref()),
            crate::ext_header::body_eid::QUERY_VALUE,
        )
        .map_or(0, |ext| match &ext.body {
            QueryExtEntryViewVariant::CodecZenohQueryValueZbuf(zbuf) => match &zbuf.after_shm {
                QueryValueZbufAfterShm::NotAfterShm { value } => {
                    crate::encoding::split_value_body(value.into_inner())
                        .map_or(0, |(_, payload)| payload.len())
                }
                QueryValueZbufAfterShm::AfterShm { slices, .. } => slices
                    .inner()
                    .iter()
                    .map(|slice| crate::put_payload::slice_len(&slice))
                    .sum(),
            },
            _ => 0,
        })
    }

    /// A generic extension entry as the entry of a Query's chain. The three
    /// entries a Query is built with (the value, the source info, the
    /// attachment) are all plain, so a ZBuf body becomes the plain shape of the
    /// Query's own ZBuf body, with the length and the bytes it had and no
    /// encoding and no slices; the unit and z64 arms and an unknown encoding
    /// carry over unchanged.
    ///
    /// The ZBuf body moves across as it is, so the profile holds both bodies'
    /// bytes in one container: true of every profile wz stores at, the heap, the
    /// receive-side one and a node's deployment, which gives both the same
    /// capacity.
    pub fn query_ext_from_generic<S>(ext: ExtEntryOwned<S>) -> QueryExtEntryOwned<S>
    where
        S: ExtEntryStorage
            + QueryExtEntryStorage
            + HoldsBytes<
                QueryValueZbufValueField,
                Bytes = <S as HoldsBytes<ExtZbufValueField>>::Bytes,
            >,
    {
        let body = match ext.body {
            ExtEntryOwnedVariant::CodecZenohExtUnit(unit) => {
                QueryExtEntryOwnedVariant::CodecZenohExtUnit(unit)
            }
            ExtEntryOwnedVariant::CodecZenohExtZint(zint) => {
                QueryExtEntryOwnedVariant::CodecZenohExtZint(zint)
            }
            ExtEntryOwnedVariant::CodecZenohExtZbuf(z) => {
                QueryExtEntryOwnedVariant::CodecZenohQueryValueZbuf(QueryValueZbufOwned {
                    after_shm: QueryValueZbufAfterShm::NotAfterShm { value: z.value },
                    slice_count: None,
                })
            }
            ExtEntryOwnedVariant::Default { tag, body } => {
                // The two entries read the same two-bit tag and name the same arms, so a tag the
                // generic entry's default arm holds is one the Query's holds. The conversion
                // proves it at compile time: it builds only when the target admits every tag the
                // source can hold, so a codec change that gives the two different arms stops the
                // build here.
                QueryExtEntryOwnedVariant::Default {
                    tag: QueryExtEntryUnknownTag::from_unknown(tag),
                    body,
                }
            }
        };
        QueryExtEntryOwned {
            header: ext.header,
            body,
        }
    }
}

#[cfg(feature = "codec-request")]
pub use query::query_ext_from_generic;
#[cfg(all(feature = "codec-request", feature = "alloc"))]
pub use query::{query_value_payload_len, query_view_value_len};

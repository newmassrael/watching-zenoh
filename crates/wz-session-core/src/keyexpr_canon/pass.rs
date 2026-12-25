// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The pass that judges a key text and writes its canonical form.
//!
//! It names nothing of this crate, because two crates compile this file: the session core, and
//! the switchboard generator (`wz-switchboard-codegen`), which writes generated code the session
//! core compiles and so cannot depend on it.

use core::fmt;

/// Errors a key text is refused with when it violates
/// the structural keyexpr grammar that zenoh-pico's
/// `_z_keyexpr_canonize` enforces.
///
/// The variant names mirror zenoh-pico's `zp_keyexpr_canon_status_t`
/// values (`Z_KEYEXPR_CANON_*`) so cross-referencing the C
/// implementation stays mechanical.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum KeyexprCanonError {
    /// A `/`-delimited segment was empty (`home//temp`, leading
    /// `/`, or trailing `/`). zenoh-pico:
    /// `Z_KEYEXPR_CANON_EMPTY_CHUNK`.
    EmptyChunk,
    /// A chunk contained `#` or `?`, both of which are reserved
    /// outside the keyexpr grammar. zenoh-pico:
    /// `Z_KEYEXPR_CANON_CONTAINS_SHARP_OR_QMARK`.
    ContainsSharpOrQmark,
    /// Two consecutive `$` (e.g. `$$`) or `$` immediately after a
    /// completed `$*` (e.g. `$*$`) — the second `$` is unbound.
    /// zenoh-pico: `Z_KEYEXPR_CANON_DOLLAR_AFTER_DOLLAR_OR_STAR`.
    DollarAfterDollarOrStar,
    /// A bare `*` appeared mid-chunk (not as a single-chunk wild
    /// `*`, not as part of a super-wild `**`, not preceded by the
    /// `$` of `$*`). zenoh-pico: `Z_KEYEXPR_CANON_STARS_IN_CHUNK`.
    StarsInChunk,
    /// A `$` appeared without a following `*` (e.g. `foo$`,
    /// `foo$bar`). zenoh-pico:
    /// `Z_KEYEXPR_CANON_CONTAINS_UNBOUND_DOLLAR`.
    ContainsUnboundDollar,
    /// R311gb (Track 2) — the canonical form would exceed the
    /// no-alloc output buffer: more than `MAX_KEYEXPR_BYTES` bytes
    /// or more than `MAX_KEYEXPR_CHUNKS` `/`-separated chunks. This
    /// variant has **no zenoh-pico mirror** (it is a wz-side bounded-
    /// backing concern, not a grammar status); it is only ever
    /// returned on the no-alloc (MCU) backing — the `alloc` (AP)
    /// backing grows its buffer and never produces it. Fail-fast per
    /// the session core's `bounded` contract: no silent truncation.
    ExceedsCapacity,
}

impl fmt::Display for KeyexprCanonError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::EmptyChunk => f.write_str("keyexpr canon: empty `/`-delimited chunk"),
            Self::ContainsSharpOrQmark => {
                f.write_str("keyexpr canon: chunk contains reserved `#` or `?`")
            }
            Self::DollarAfterDollarOrStar => {
                f.write_str("keyexpr canon: `$` after `$` or completed `$*`")
            }
            Self::StarsInChunk => {
                f.write_str("keyexpr canon: bare `*` mid-chunk (must be `$*`, `*`, or `**`)")
            }
            Self::ContainsUnboundDollar => f.write_str("keyexpr canon: `$` not followed by `*`"),
            Self::ExceedsCapacity => f.write_str(
                "keyexpr canon: canonical form exceeds the deploy-declared capacity \
                 (MAX_KEYEXPR_BYTES / MAX_KEYEXPR_CHUNKS)",
            ),
        }
    }
}

impl core::error::Error for KeyexprCanonError {}

/// Internal classification of one chunk's structural shape after
/// per-character validation. Drives the chunk-level rewriting
/// decisions ("lone `$*` → `*`", "drop `*` after `**`", etc.).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum ChunkShape {
    /// Exactly `*`. Matches one chunk (when not immediately after a
    /// super-wild).
    SingleStar,
    /// Exactly `**`. Super-wild — matches zero or more chunks.
    DoubleStar,
    /// Exactly `$*`. Canonicalizes to `*`.
    LoneDollarStar,
    /// Chunk contains literal bytes possibly interleaved with one
    /// or more `$*` DSL tokens. Stored verbatim after validation.
    Mixed,
}

/// Which upstream's canonical form to produce.
///
/// # R311y564 — the two references genuinely DISAGREE, on one case
///
/// This enum exists because a measurement said so, not because a
/// design wanted a knob. The real `libzenohc.so` and the real
/// `libzenohpico.so` were handed the same thirteen inputs; they
/// agreed on eleven, and split on what a `$*`-spelled single wild
/// does INSIDE a wild run:
///
/// | input | zenoh-c | zenoh-pico |
/// |---|---|---|
/// | `**/$*/temp` | `*/**/temp` | `**/*/temp` |
/// | `**/*` | `*/**` | `*/**` |
///
/// So pico's reorder pass treats a `$*` chunk as an ordinary chunk
/// that ENDS the wild run and only later rewrites it to `*`, while
/// zenoh-c folds it into the run first. Neither is a wz choice to
/// make: a drop-in has to answer whatever the ABI it is standing in
/// for answers, and picking one would make the other ABI's
/// pure-function oracle red.
///
/// Everything else — including the reorder itself — is shared, which
/// is why this is a two-variant flag rather than two canonizers.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum KeyexprDialect {
    /// zenoh-pico's form. wz's own wire path uses it, because wz is
    /// pico-faithful everywhere else too.
    Pico,
    /// zenoh-c's form, for the `wz-capi-c` drop-in.
    ZenohC,
}

// The bytes of a text the canonical form's reader has handed out on this thread, which a test
// holds to the text's length.
#[cfg(test)]
std::thread_local! {
    pub(super) static BYTES_READ: core::cell::Cell<usize> = const { core::cell::Cell::new(0) };
}

/// Where [`canon_pass`] reads a text and writes its canonical form: the one interface of the
/// writers, so the pass is one body for every one of them (into a caller's room, over the text,
/// against the text, into nothing, into a string).
pub(super) trait FormOut {
    /// The text's next byte, `None` past its end.
    fn read(&mut self) -> Option<u8>;

    /// Write the byte [`Self::read`] handed out last into the form; `false` where the form has
    /// no room for it, or is not the text it is held to.
    fn keep(&mut self) -> bool;

    /// Write `spelling`, which the text need not hold where it is written; `false` as for
    /// [`Self::keep`].
    fn spell(&mut self, spelling: &'static str) -> bool;

    /// A chunk of the text is read to its end, or the form is; `false` as for [`Self::keep`], for
    /// a write the writer held until now.
    fn settle(&mut self) -> bool {
        true
    }
}

/// What the bytes of the chunk read so far are, as far as the chunk's shape and its refusals go.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Chunk {
    /// No byte of it.
    Start,
    /// `*`.
    Star,
    /// `**`.
    Stars,
    /// Any other chunk. `in_dollar` is zenoh-pico's after the last byte judged (0, 1 after a
    /// `$`, 3 after a `$*`); `lone` holds while the chunk is `$*` tokens alone, or the first
    /// `$` of one, none of it written yet; `held` is a `$` read after a `$*`, which a `*` must
    /// follow and which the two drop, a run of `$*` being written once.
    Text {
        in_dollar: u8,
        lone: bool,
        held: bool,
    },
}

/// zenoh-pico's judgement of one byte of a chunk, in `__zp_canon_prefix`
/// (`vendor/zenoh-pico/src/session/keyexpr.c` @
/// `for (char const *c = chunk_start; (c < chunk_end) && (ret == Z_KEYEXPR_CANON_SUCCESS);`): its
/// `in_dollar` after `byte`, or the refusal `byte` earns there.
pub(super) fn judge(in_dollar: u8, byte: u8) -> Result<u8, KeyexprCanonError> {
    // Told apart by one comparison first: a letter then meets no table of the grammar's bytes.
    if byte > b'*' {
        if byte == b'?' {
            return Err(KeyexprCanonError::ContainsSharpOrQmark);
        }
    } else {
        match byte {
            b'#' => return Err(KeyexprCanonError::ContainsSharpOrQmark),
            b'$' if in_dollar != 0 => return Err(KeyexprCanonError::DollarAfterDollarOrStar),
            b'$' => return Ok(1),
            b'*' if in_dollar != 1 => return Err(KeyexprCanonError::StarsInChunk),
            b'*' => return Ok(3),
            _ => {}
        }
    }
    if in_dollar == 1 {
        return Err(KeyexprCanonError::ContainsUnboundDollar);
    }
    Ok(0)
}

/// The one pass that judges a text and writes its canonical form, reading each byte once, left
/// to right, with nothing read again and no buffer: every `/`-separated chunk is judged as it is
/// read and written in its canonical form (a `$*` run written once, a lone `$*` as `*`), and a
/// wild RUN of `*` / `**` chunks is held as a count of `*` and a bit for `**` and written, when
/// the run ends, as every `*` first and then at most one `**`. A form of more
/// than `chunk_bound` chunks is refused at the chunk that would pass it.
///
/// The run is REORDERED, not absorbed (R311y564): `a/**/b` matches `a/b` and `a/**/*/b` does
/// not, so dropping a `*` after `**` would widen the key. The real `libzenohc.so` and
/// `libzenohpico.so` each write `home/**/*/temp` as `home/*/**/temp`, and the two ABIs'
/// pure-function oracles hold that on every run.
///
/// A write the writer refuses (no room, or a form that is not the text it is held to) is held in
/// `refused` and answered when the chunk being read ends: a chunk's own grammar refusals come
/// first, as a writer is never handed a chunk the grammar refuses. The form never grows past what
/// is read (each chunk written stands for a chunk read at least as long, each `/` for a `/`), so
/// a writer over the text writes only bytes already read.
pub(super) struct Pass {
    dialect: KeyexprDialect,
    chunk_bound: usize,
    chunk: Chunk,
    /// The `*` chunks of the wild run read and not written yet.
    singles: usize,
    /// Whether the wild run read and not written holds a `**`.
    double: bool,
    /// The chunks of the form written so far.
    written: usize,
    /// Whether a write was refused.
    refused: bool,
}

impl Pass {
    pub(super) fn new(dialect: KeyexprDialect, chunk_bound: usize) -> Self {
        Self {
            dialect,
            chunk_bound,
            chunk: Chunk::Start,
            singles: 0,
            double: false,
            written: 0,
            refused: false,
        }
    }

    /// Keep the byte just read, unless a write was refused before.
    fn keep(&mut self, out: &mut dyn FormOut) {
        if !self.refused && !out.keep() {
            self.refused = true;
        }
    }

    /// Write `spelling`, unless a write was refused before.
    // Out of line: its test, the dynamic call and the mark of a refusal were a copy at each
    // spelling a pass writes, where a call hands the same operands.
    #[inline(never)]
    fn spell(&mut self, out: &mut dyn FormOut, spelling: &'static str) {
        if !self.refused && !out.spell(spelling) {
            self.refused = true;
        }
    }

    /// Start a chunk of the form: count it, refused past the chunk bound, and write the `/`
    /// before it.
    fn open(&mut self, out: &mut dyn FormOut) {
        if self.written >= self.chunk_bound {
            self.refused = true;
        }
        if self.written > 0 {
            self.spell(out, "/");
        }
        // At most the chunks of the text, so the sum does not saturate.
        self.written = self.written.saturating_add(1);
    }

    /// Write the wild run held: every `*` first, then at most one `**`.
    fn write_run(&mut self, out: &mut dyn FormOut) {
        while self.singles > 0 {
            self.singles = self.singles.saturating_sub(1);
            self.open(out);
            self.spell(out, "*");
        }
        if self.double {
            self.double = false;
            self.open(out);
            self.spell(out, "**");
        }
    }

    /// Judge one byte of a chunk, any byte but `/`, and write it where it is a byte of a literal
    /// chunk.
    pub(super) fn byte(
        &mut self,
        byte: u8,
        out: &mut dyn FormOut,
    ) -> Result<(), KeyexprCanonError> {
        let (in_dollar, lone) = match self.chunk {
            Chunk::Start if byte == b'*' => {
                self.chunk = Chunk::Star;
                return Ok(());
            }
            Chunk::Star if byte == b'*' => {
                self.chunk = Chunk::Stars;
                return Ok(());
            }
            // A chunk that starts with `*` and is not `*` or `**`: pico's machine refuses that
            // first `*`, whatever follows it.
            Chunk::Star | Chunk::Stars => return Err(KeyexprCanonError::StarsInChunk),
            Chunk::Start => (0, true),
            Chunk::Text {
                held: true, lone, ..
            } if byte == b'*' => {
                self.chunk = Chunk::Text {
                    in_dollar: 3,
                    lone,
                    held: false,
                };
                return Ok(());
            }
            Chunk::Text { held: true, .. } => {
                return Err(KeyexprCanonError::DollarAfterDollarOrStar)
            }
            Chunk::Text {
                in_dollar: 3, lone, ..
            } if byte == b'$' => {
                self.chunk = Chunk::Text {
                    in_dollar: 3,
                    lone,
                    held: true,
                };
                return Ok(());
            }
            Chunk::Text {
                in_dollar, lone, ..
            } => (in_dollar, lone),
        };
        let after = judge(in_dollar, byte)?;
        let still_lone = lone && matches!(byte, b'$' | b'*');
        if !still_lone {
            if lone {
                // The chunk turns literal at this byte: the run before it, the `/`, and the
                // one `$*` the tokens it began with are written as.
                self.write_run(out);
                self.open(out);
                if in_dollar == 3 {
                    self.spell(out, "$*");
                }
            }
            self.keep(out);
        }
        self.chunk = Chunk::Text {
            in_dollar: after,
            lone: still_lone,
            held: false,
        };
        Ok(())
    }

    /// The shape of the chunk read, judged at its end, or the refusal its end earns.
    pub(super) fn shape(&self) -> Result<ChunkShape, KeyexprCanonError> {
        match self.chunk {
            Chunk::Start => Err(KeyexprCanonError::EmptyChunk),
            Chunk::Star => Ok(ChunkShape::SingleStar),
            Chunk::Stars => Ok(ChunkShape::DoubleStar),
            Chunk::Text { held: true, .. } => Err(KeyexprCanonError::DollarAfterDollarOrStar),
            Chunk::Text { in_dollar: 1, .. } => Err(KeyexprCanonError::ContainsUnboundDollar),
            Chunk::Text { lone: true, .. } => Ok(ChunkShape::LoneDollarStar),
            Chunk::Text { .. } => Ok(ChunkShape::Mixed),
        }
    }

    /// End the chunk read: judge its shape, fold it into the run or write what ends the run, and
    /// answer a write refused while it was read.
    fn end_chunk(&mut self, out: &mut dyn FormOut) -> Result<(), KeyexprCanonError> {
        let shape = self.shape()?;
        self.chunk = Chunk::Start;
        // The ONE case the two dialects split on (see [`KeyexprDialect`]): pico ends the wild run
        // at a `$*` chunk and writes `*` after whatever the run held; zenoh-c folds it into the
        // run.
        match shape {
            ChunkShape::SingleStar => self.singles = self.singles.saturating_add(1),
            ChunkShape::LoneDollarStar if self.dialect == KeyexprDialect::ZenohC => {
                self.singles = self.singles.saturating_add(1);
            }
            ChunkShape::DoubleStar => self.double = true,
            ChunkShape::LoneDollarStar => {
                self.write_run(out);
                self.open(out);
                self.spell(out, "*");
            }
            ChunkShape::Mixed => {}
        }
        if !self.refused && !out.settle() {
            self.refused = true;
        }
        if self.refused {
            return Err(KeyexprCanonError::ExceedsCapacity);
        }
        Ok(())
    }
}

/// The canonical form of the text `out` reads, written into `out` in one pass, or the refusal
/// that stopped it. A form of more than `chunk_bound` chunks is refused.
pub(super) fn canon_pass(
    out: &mut dyn FormOut,
    dialect: KeyexprDialect,
    chunk_bound: usize,
) -> Result<(), KeyexprCanonError> {
    let mut pass = Pass::new(dialect, chunk_bound);
    while let Some(byte) = out.read() {
        #[cfg(test)]
        BYTES_READ.with(|read| read.set(read.get().saturating_add(1)));
        if byte == b'/' {
            pass.end_chunk(out)?;
        } else {
            pass.byte(byte, out)?;
        }
    }
    // A keyexpr may END in a wild run, so the run is written at the end too.
    pass.end_chunk(out)?;
    pass.write_run(out);
    if pass.refused || !out.settle() {
        return Err(KeyexprCanonError::ExceedsCapacity);
    }
    Ok(())
}

/// The form of `text` handed to `sink` as spans of the text and spellings. A span ends where a
/// byte is dropped or spelled, or where a chunk ends, each at an ASCII byte, so every span is
/// text.
struct IntoSink<'i, 's> {
    text: &'i str,
    at: usize,
    /// The span kept and not handed to the sink yet.
    from: usize,
    to: usize,
    sink: &'s mut dyn FnMut(&str) -> bool,
}

impl IntoSink<'_, '_> {
    fn flush(&mut self) -> bool {
        if self.from >= self.to {
            return true;
        }
        let span = self.text.get(self.from..self.to).unwrap_or_default();
        self.from = self.to;
        (self.sink)(span)
    }
}

impl FormOut for IntoSink<'_, '_> {
    fn read(&mut self) -> Option<u8> {
        let byte = *self.text.as_bytes().get(self.at)?;
        self.at = self.at.saturating_add(1);
        Some(byte)
    }

    fn keep(&mut self) -> bool {
        let here = self.at.saturating_sub(1);
        if here != self.to {
            if !self.flush() {
                return false;
            }
            self.from = here;
        }
        self.to = self.at;
        true
    }

    fn spell(&mut self, spelling: &'static str) -> bool {
        self.flush() && (self.sink)(spelling)
    }

    fn settle(&mut self) -> bool {
        self.flush()
    }
}

/// The canonical form of `input`, handed to `sink` a piece at a time as the pass writes it;
/// `false` from the sink refuses the form as [`KeyexprCanonError::ExceedsCapacity`]. Not generic
/// over the sink: one copy of the pass serves every policy.
pub(super) fn write_canonical(
    input: &str,
    dialect: KeyexprDialect,
    chunk_bound: usize,
    sink: &mut dyn FnMut(&str) -> bool,
) -> Result<(), KeyexprCanonError> {
    let mut out = IntoSink {
        text: input,
        at: 0,
        from: 0,
        to: 0,
        sink,
    };
    canon_pass(&mut out, dialect, chunk_bound)
}

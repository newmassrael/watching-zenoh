// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
//! Python's `\b`, `\B` and `$` outside MULTILINE, written with no look-around so the regex
//! crate's automata run them on any text.
//!
//! The crate's `\b` reads its own `\w`, which is not Python's, and the crate has no
//! look-around to state Python's. A boundary is read instead from what the pattern puts beside
//! it. Beside a character whose word-ness the pattern fixes, it is a condition on the character
//! on its other side, and the atom that reads that character is narrowed to the word characters
//! or to the others: a quantified atom gives its first or last count to the condition, and its
//! empty case is kept or dropped by what stands beyond it. Where neither side is fixed, the atom
//! before the boundary is taken apart until one is: a class split by word-ness, a repetition's
//! last count taken out of it, a repetition that can read nothing or an alternation turned into
//! alternatives, each followed by its own reading of the rest. A condition on the character
//! before a match is met by consuming it: the pattern is written once after a word character
//! and once after another, behind a one-character lead and an empty group that marks where the
//! match starts. A condition on the character after a match is consumed after an empty group
//! that marks where it ends, and `$` is `\n?\z` after that mark.
//!
//! Every step keeps the order in which Python's backtracking tries the pattern's paths, so the
//! automata's leftmost-first match is Python's match: a split atom reads one character at one
//! place, where one half at most matches; a quantifier keeps the order of its counts; an
//! alternation keeps the order of its alternatives, each followed by the rest. A group is
//! written as two empty groups, one where it opens and one where it closes, so the rewrite never
//! has to keep a group whole. A pattern whose boundary these steps cannot place has no rewrite.

use regex_syntax::hir::{Capture, Class, ClassUnicode, Hir, HirKind, Look, Repetition};

use super::in_class;

/// What the pattern fixes about the character on one side of a place in it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Ctx {
    /// A word character (`true`) or another; the start of the text or of a line is another.
    Known(bool),
    /// The end of the text, where a fullmatch ends: no word character, and `$` holds there.
    End,
    /// Past the end of the match: a condition there is met by consuming after the end mark.
    Outside,
    /// No path may end here without consuming.
    Never,
    /// Nothing.
    Unknown,
}

impl Ctx {
    fn word(self) -> Option<bool> {
        match self {
            Ctx::Known(word) => Some(word),
            Ctx::End => Some(false),
            Ctx::Outside | Ctx::Never | Ctx::Unknown => None,
        }
    }
}

/// The word-ness of the characters a pattern can read at one of its ends.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Side {
    Nothing,
    Word,
    Other,
    Both,
}

impl Side {
    fn of(word: bool) -> Side {
        if word {
            Side::Word
        } else {
            Side::Other
        }
    }

    fn or(self, other: Side) -> Side {
        match (self, other) {
            (Side::Nothing, side) | (side, Side::Nothing) => side,
            (a, b) if a == b => a,
            _ => Side::Both,
        }
    }

    /// What is fixed about a character read from this side when the run may also read none,
    /// `beyond` standing past it.
    fn settle(self, beyond: Ctx) -> Ctx {
        match (self, beyond.word()) {
            (Side::Nothing, _) => beyond,
            (Side::Word, Some(true)) => Ctx::Known(true),
            (Side::Other, Some(false)) => Ctx::Known(false),
            _ => Ctx::Unknown,
        }
    }

    /// What is fixed about a character read from this side when the run always reads one.
    fn fixed(self) -> Ctx {
        match self {
            Side::Word => Ctx::Known(true),
            Side::Other => Ctx::Known(false),
            Side::Nothing | Side::Both => Ctx::Unknown,
        }
    }
}

/// What the first character a run consumes must be.
#[derive(Clone, Copy, Debug)]
enum Want {
    /// A word character (`true`) or another.
    Word(bool),
    /// Any: the run must consume.
    Any,
}

/// The items of a concatenation, or the one item another node is.
fn items(hir: &Hir) -> Vec<Hir> {
    match hir.kind() {
        HirKind::Concat(subs) => subs.clone(),
        HirKind::Empty => Vec::new(),
        _ => vec![hir.clone()],
    }
}

/// Whether `hir` can match nothing at all.
fn fails(hir: &Hir) -> bool {
    hir.properties().minimum_len().is_none()
}

/// The concatenation of `run`; one that holds a node that cannot match cannot match.
fn joined(run: Vec<Hir>) -> Hir {
    if run.iter().any(fails) {
        Hir::fail()
    } else {
        Hir::concat(run)
    }
}

/// `first` followed by `rest`.
fn then(first: Hir, rest: &[Hir]) -> Hir {
    let mut run = vec![first];
    run.extend_from_slice(rest);
    joined(run)
}

/// The alternation of the arms that can match, in their order.
fn either(arms: Vec<Hir>) -> Hir {
    Hir::alternation(arms.into_iter().filter(|arm| !fails(arm)).collect())
}

fn nullable(hir: &Hir) -> bool {
    hir.properties().minimum_len() == Some(0)
}

fn zero_width(hir: &Hir) -> bool {
    hir.properties().maximum_len() == Some(0)
}

/// `Some(false)` for a `\b`, `Some(true)` for a `\B`.
fn boundary(hir: &Hir) -> Option<bool> {
    match hir.kind() {
        HirKind::Look(Look::WordUnicode | Look::WordAscii) => Some(false),
        HirKind::Look(Look::WordUnicodeNegate | Look::WordAsciiNegate) => Some(true),
        _ => None,
    }
}

/// Python's `$` outside MULTILINE, which the translation writes as the crate's CRLF `$`: no
/// Python pattern states that one.
fn dollar(hir: &Hir) -> bool {
    matches!(hir.kind(), HirKind::Look(Look::EndCRLF))
}

fn line_start(hir: &Hir) -> bool {
    matches!(
        hir.kind(),
        HirKind::Look(Look::Start | Look::StartLF | Look::StartCRLF)
    )
}

fn line_end(hir: &Hir) -> bool {
    matches!(
        hir.kind(),
        HirKind::Look(Look::End | Look::EndLF | Look::EndCRLF)
    )
}

/// Whether `hir` holds an assertion this rewrite replaces, or a word assertion it cannot.
fn reads_around(hir: &Hir) -> bool {
    let looks = hir.properties().look_set();
    looks.contains_word() || looks.contains(Look::EndCRLF)
}

/// The empty group `index`, which marks a place.
pub(super) fn mark(index: u32) -> Hir {
    Hir::capture(Capture {
        index,
        name: None,
        sub: Box::new(Hir::empty()),
    })
}

/// `x{m,n}` as `x{m-1,n-1}`, of a repetition that reads at least one count.
fn fewer(rep: &Repetition) -> Hir {
    Hir::repetition(Repetition {
        min: rep.min.saturating_sub(1),
        max: rep.max.map(|max| max - 1),
        greedy: rep.greedy,
        sub: rep.sub.clone(),
    })
}

/// The pattern with each of its `groups` groups `i` written as the empty group `i` where it
/// opens and the empty group `groups + i` where it closes.
pub(super) fn marked(hir: &Hir, groups: u32) -> Hir {
    match hir.kind() {
        HirKind::Capture(group) => Hir::concat(vec![
            mark(group.index),
            marked(&group.sub, groups),
            mark(groups + group.index),
        ]),
        HirKind::Concat(subs) => Hir::concat(subs.iter().map(|sub| marked(sub, groups)).collect()),
        HirKind::Alternation(alts) => {
            Hir::alternation(alts.iter().map(|alt| marked(alt, groups)).collect())
        }
        HirKind::Repetition(rep) => Hir::repetition(Repetition {
            min: rep.min,
            max: rep.max,
            greedy: rep.greedy,
            sub: Box::new(marked(&rep.sub, groups)),
        }),
        _ => hir.clone(),
    }
}

/// The pattern as CPython 3.12 reads it on an empty text, where `\B` never holds.
pub(super) fn on_empty_text(hir: &Hir) -> Hir {
    match hir.kind() {
        HirKind::Look(Look::WordUnicodeNegate | Look::WordAsciiNegate) => Hir::fail(),
        HirKind::Capture(group) => Hir::capture(Capture {
            index: group.index,
            name: group.name.clone(),
            sub: Box::new(on_empty_text(&group.sub)),
        }),
        HirKind::Concat(subs) => joined(subs.iter().map(on_empty_text).collect()),
        HirKind::Alternation(alts) => either(alts.iter().map(on_empty_text).collect()),
        HirKind::Repetition(rep) => Hir::repetition(Repetition {
            min: rep.min,
            max: rep.max,
            greedy: rep.greedy,
            sub: Box::new(on_empty_text(&rep.sub)),
        }),
        _ => hir.clone(),
    }
}

/// Whether every path of `hir` that consumes nothing comes after every path that consumes, in
/// the order Python's backtracking tries them, so that an empty match at a place is the only
/// match there.
pub(super) fn empty_last(hir: &Hir) -> bool {
    match hir.kind() {
        HirKind::Empty | HirKind::Look(_) | HirKind::Literal(_) | HirKind::Class(_) => true,
        HirKind::Capture(group) => empty_last(&group.sub),
        HirKind::Repetition(rep) => {
            rep.max == Some(0) || (!nullable(&rep.sub) && (rep.greedy || rep.min > 0))
        }
        HirKind::Concat(subs) => subs.iter().all(empty_last),
        HirKind::Alternation(alts) => alts.iter().enumerate().all(|(i, alt)| {
            empty_last(alt) && (!nullable(alt) || alts[i + 1..].iter().all(zero_width))
        }),
    }
}

/// The rewrite of one pattern's boundaries, with Python's `\w` under its flags.
pub(super) struct Bounds {
    word: ClassUnicode,
    other: ClassUnicode,
    /// The index of the empty group that marks the end of a match whose next character is read.
    end: u32,
}

impl Bounds {
    pub(super) fn new(word: &ClassUnicode, end: u32) -> Bounds {
        let mut other = word.clone();
        other.negate();
        Bounds {
            word: word.clone(),
            other,
            end,
        }
    }

    /// The word characters, or the others.
    pub(super) fn class(&self, word: bool) -> Hir {
        Hir::class(Class::Unicode(if word {
            self.word.clone()
        } else {
            self.other.clone()
        }))
    }

    /// `class` narrowed to its word characters or to the others.
    fn narrow(&self, class: &ClassUnicode, word: bool) -> ClassUnicode {
        let mut out = class.clone();
        out.intersect(if word { &self.word } else { &self.other });
        out
    }

    fn side(&self, class: &ClassUnicode) -> Side {
        let words = !self.narrow(class, true).ranges().is_empty();
        let others = !self.narrow(class, false).ranges().is_empty();
        match (words, others) {
            (true, true) => Side::Both,
            (true, false) => Side::Word,
            (false, true) => Side::Other,
            (false, false) => Side::Nothing,
        }
    }

    /// The word-ness of a literal's first (`front`) or last character.
    fn literal_side(&self, bytes: &[u8], front: bool) -> Side {
        let text = std::str::from_utf8(bytes).ok();
        let edge = text.and_then(|text| {
            if front {
                text.chars().next()
            } else {
                text.chars().next_back()
            }
        });
        edge.map_or(Side::Both, |c| Side::of(in_class(&self.word, c)))
    }

    /// What `hir` can read first (`front`) or last, and whether it can read nothing.
    fn edge(&self, hir: &Hir, front: bool) -> (Side, bool) {
        match hir.kind() {
            HirKind::Empty | HirKind::Look(_) => (Side::Nothing, true),
            HirKind::Literal(lit) => (self.literal_side(&lit.0, front), false),
            HirKind::Class(Class::Unicode(class)) => (self.side(class), false),
            HirKind::Class(Class::Bytes(class)) if class.ranges().is_empty() => {
                (Side::Nothing, false)
            }
            HirKind::Class(Class::Bytes(_)) => (Side::Both, false),
            HirKind::Repetition(rep) if rep.max == Some(0) => (Side::Nothing, true),
            HirKind::Repetition(rep) => {
                let (side, empty) = self.edge(&rep.sub, front);
                (side, empty || rep.min == 0)
            }
            HirKind::Capture(group) => self.edge(&group.sub, front),
            HirKind::Concat(subs) if front => self.run_edge(subs.iter(), true),
            HirKind::Concat(subs) => self.run_edge(subs.iter().rev(), false),
            HirKind::Alternation(alts) => {
                alts.iter()
                    .fold((Side::Nothing, false), |(side, empty), alt| {
                        let (next, none) = self.edge(alt, front);
                        (side.or(next), empty || none)
                    })
            }
        }
    }

    fn run_edge<'h>(&self, run: impl Iterator<Item = &'h Hir>, front: bool) -> (Side, bool) {
        let mut side = Side::Nothing;
        for hir in run {
            let (next, empty) = self.edge(hir, front);
            side = side.or(next);
            if !empty {
                return (side, false);
            }
        }
        (side, true)
    }

    /// What is fixed about the character before the end of `run`, `before` preceding it.
    fn before_end(&self, run: &[Hir], before: Ctx) -> Ctx {
        let mut side = Side::Nothing;
        for hir in run.iter().rev() {
            if line_start(hir) {
                return side.settle(Ctx::Known(false));
            }
            let (next, empty) = self.edge(hir, false);
            side = side.or(next);
            if !empty {
                return side.fixed();
            }
        }
        side.settle(before)
    }

    /// What is fixed about the character after the start of `run`, `after` following it.
    fn after_start(&self, run: &[Hir], after: Ctx) -> Ctx {
        let mut side = Side::Nothing;
        for hir in run {
            if line_end(hir) {
                return side.settle(Ctx::Known(false));
            }
            let (next, empty) = self.edge(hir, true);
            side = side.or(next);
            if !empty {
                return side.fixed();
            }
        }
        side.settle(after)
    }

    /// `hir`, already `marked`, with no `\b`, `\B` or `$` left, read after a word
    /// character (`before`) or another and with `after` past it; none when a boundary cannot be
    /// placed.
    pub(super) fn rewrite(&self, hir: &Hir, before: bool, after: Ctx) -> Option<Hir> {
        let out = self.run(items(hir), Ctx::Known(before), after)?;
        (!reads_around(&out)).then_some(out)
    }

    /// `hir`'s paths that consume, in their order, rewritten as [`Bounds::rewrite`] does: what
    /// Python's finditer tries at the place of an empty match.
    pub(super) fn consuming(&self, hir: &Hir) -> Option<Hir> {
        self.first(&items(hir), Want::Any, Ctx::Never)
    }

    fn run(&self, mut run: Vec<Hir>, before: Ctx, after: Ctx) -> Option<Hir> {
        while let Some(at) = run.iter().position(|hir| boundary(hir).is_some()) {
            let negated = boundary(&run[at]) == Some(true);
            // What one side must be for the other: `\b` holds where they differ, `\B` where
            // they agree.
            let needs = |side: bool| if negated { side } else { !side };
            let prev = self.before_end(&run[..at], before).word();
            let next = self.after_start(&run[at + 1..], after).word();
            run = match (prev, next) {
                (Some(prev), Some(next)) => {
                    if next != needs(prev) {
                        return Some(Hir::fail());
                    }
                    run.remove(at);
                    run
                }
                (Some(prev), None) => {
                    let tail = self.first(&run[at + 1..], Want::Word(needs(prev)), after)?;
                    let mut head = run[..at].to_vec();
                    head.extend(items(&tail));
                    head
                }
                (None, Some(next)) => {
                    let head = self.last(&run[..at], needs(next), before)?;
                    let mut out = items(&head);
                    out.extend_from_slice(&run[at + 1..]);
                    out
                }
                (None, None) => self.split(&run, at, before, after)?,
            };
        }
        for i in 0..run.len() {
            if reads_around(&run[i]) && !dollar(&run[i]) {
                let before = self.before_end(&run[..i], before);
                let after = self.after_start(&run[i + 1..], after);
                run[i] = self.group(&run[i], before, after)?;
            }
        }
        if let Some(at) = run.iter().position(dollar) {
            // Only the groups' closing marks may stand after it, at the same place.
            let marks_only = run[at + 1..]
                .iter()
                .all(|hir| zero_width(hir) && !matches!(hir.kind(), HirKind::Look(_)));
            if !marks_only {
                return None;
            }
            run.remove(at);
            run.push(match after {
                Ctx::Outside => self.dollar_end(),
                Ctx::End => Hir::look(Look::End),
                _ => return None,
            });
        }
        Some(joined(run))
    }

    /// A group of the run whose own boundaries are read with `before` and `after` beside it.
    fn group(&self, hir: &Hir, before: Ctx, after: Ctx) -> Option<Hir> {
        match hir.kind() {
            HirKind::Alternation(alts) => {
                let arms = alts.iter().map(|alt| self.run(items(alt), before, after));
                Some(either(arms.collect::<Option<_>>()?))
            }
            HirKind::Repetition(rep) => {
                // A count follows the one before it or what precedes the repetition.
                let before = self.edge(&rep.sub, false).0.settle(before);
                let after = self.edge(&rep.sub, true).0.settle(after);
                Some(Hir::repetition(Repetition {
                    min: rep.min,
                    max: rep.max,
                    greedy: rep.greedy,
                    sub: Box::new(self.run(items(&rep.sub), before, after)?),
                }))
            }
            _ => None,
        }
    }

    /// The run with the atom before a boundary at `at`, where neither side is fixed, taken
    /// apart so that its last character is.
    fn split(&self, run: &[Hir], at: usize, before: Ctx, after: Ctx) -> Option<Vec<Hir>> {
        let j = run[..at].iter().rposition(|hir| !zero_width(hir))?;
        let (head, rest) = (&run[..j], &run[j + 1..]);
        let arm = |first: Vec<Hir>, before: Ctx| {
            let mut arm = first;
            arm.extend_from_slice(rest);
            self.run(arm, before, after)
        };
        let arms = match run[j].kind() {
            HirKind::Class(Class::Unicode(class)) => {
                let mut arms = Vec::new();
                for word in [true, false] {
                    let half = Hir::class(Class::Unicode(self.narrow(class, word)));
                    arms.push(then(half, &[arm(Vec::new(), Ctx::Known(word))?]));
                }
                arms
            }
            HirKind::Repetition(rep) if !nullable(&rep.sub) && rep.min > 0 => {
                let mut out = head.to_vec();
                out.push(fewer(rep));
                out.extend(items(&rep.sub));
                out.extend_from_slice(rest);
                return Some(out);
            }
            HirKind::Repetition(rep) if !nullable(&rep.sub) => {
                let some = Hir::repetition(Repetition {
                    min: 1,
                    max: rep.max,
                    greedy: rep.greedy,
                    sub: rep.sub.clone(),
                });
                let ctx = self.before_end(head, before);
                let (taken, skipped) = (arm(vec![some], ctx)?, arm(Vec::new(), ctx)?);
                if rep.greedy {
                    vec![taken, skipped]
                } else {
                    vec![skipped, taken]
                }
            }
            HirKind::Alternation(alts) => {
                let ctx = self.before_end(head, before);
                alts.iter()
                    .map(|alt| arm(items(alt), ctx))
                    .collect::<Option<_>>()?
            }
            _ => return None,
        };
        let mut out = head.to_vec();
        out.push(either(arms));
        Some(out)
    }

    /// `run` with the first character it consumes narrowed to `want`; a path that consumes
    /// nothing meets `want` by what `after` holds.
    fn first(&self, run: &[Hir], want: Want, after: Ctx) -> Option<Hir> {
        let Some((head, rest)) = run.split_first() else {
            return self.at_end(want, after);
        };
        if zero_width(head) {
            return Some(then(head.clone(), &[self.first(rest, want, after)?]));
        }
        match head.kind() {
            HirKind::Literal(_) | HirKind::Class(_) => {
                Some(then(self.narrowed(head, want, true)?, rest))
            }
            HirKind::Repetition(rep) if !nullable(&rep.sub) => {
                let first = self.first(&items(&rep.sub), want, Ctx::Never)?;
                let mut taken = vec![first, fewer(rep)];
                taken.extend_from_slice(rest);
                let taken = joined(taken);
                if rep.min > 0 {
                    return Some(taken);
                }
                let skipped = self.first(rest, want, after)?;
                Some(either(if rep.greedy {
                    vec![taken, skipped]
                } else {
                    vec![skipped, taken]
                }))
            }
            HirKind::Concat(subs) => {
                let mut all = subs.clone();
                all.extend_from_slice(rest);
                self.first(&all, want, after)
            }
            HirKind::Alternation(alts) if alts.iter().any(nullable) => {
                let arms = alts.iter().map(|alt| {
                    let mut arm = items(alt);
                    arm.extend_from_slice(rest);
                    self.first(&arm, want, after)
                });
                Some(either(arms.collect::<Option<_>>()?))
            }
            HirKind::Alternation(alts) => {
                let arms = alts
                    .iter()
                    .map(|alt| self.first(&items(alt), want, Ctx::Never));
                Some(then(either(arms.collect::<Option<_>>()?), rest))
            }
            _ => None,
        }
    }

    /// What a path that consumed nothing needs past its end.
    fn at_end(&self, want: Want, after: Ctx) -> Option<Hir> {
        match (want, after) {
            (Want::Any, _) | (_, Ctx::Never) => Some(Hir::fail()),
            (Want::Word(word), Ctx::Outside) => {
                // The character after the match, or for another the end of the text.
                let past = if word {
                    self.class(true)
                } else {
                    Hir::alternation(vec![self.class(false), Hir::look(Look::End)])
                };
                Some(Hir::concat(vec![mark(self.end), past]))
            }
            (Want::Word(word), ctx) => ctx.word().map(|is| {
                if is == word {
                    Hir::empty()
                } else {
                    Hir::fail()
                }
            }),
        }
    }

    /// Python's `$` at the end of a match: the end mark, a final newline if there is one, and
    /// the end of the text.
    fn dollar_end(&self) -> Hir {
        Hir::concat(vec![
            mark(self.end),
            Hir::repetition(Repetition {
                min: 0,
                max: Some(1),
                greedy: true,
                sub: Box::new(Hir::literal("\n".as_bytes())),
            }),
            Hir::look(Look::End),
        ])
    }

    /// A literal or a class whose first (`front`) or last character must be `want`.
    fn narrowed(&self, hir: &Hir, want: Want, front: bool) -> Option<Hir> {
        let Want::Word(word) = want else {
            return Some(hir.clone());
        };
        match hir.kind() {
            HirKind::Literal(lit) => match self.literal_side(&lit.0, front) {
                Side::Both | Side::Nothing => None,
                side if side == Side::of(word) => Some(hir.clone()),
                _ => Some(Hir::fail()),
            },
            HirKind::Class(Class::Unicode(class)) => {
                Some(Hir::class(Class::Unicode(self.narrow(class, word))))
            }
            HirKind::Class(Class::Bytes(class)) if class.ranges().is_empty() => Some(hir.clone()),
            _ => None,
        }
    }

    /// `run` with the last character it consumes narrowed to `word`; a path that consumes
    /// nothing meets it by what `before` holds.
    fn last(&self, run: &[Hir], word: bool, before: Ctx) -> Option<Hir> {
        let Some((tail, head)) = run.split_last() else {
            return before.word().map(|is| {
                if is == word {
                    Hir::empty()
                } else {
                    Hir::fail()
                }
            });
        };
        if line_start(tail) {
            // Before it stands the start of the text or a newline: no word character.
            return Some(if word {
                Hir::fail()
            } else {
                joined(run.to_vec())
            });
        }
        if zero_width(tail) {
            return Some(joined(vec![self.last(head, word, before)?, tail.clone()]));
        }
        let mut out = head.to_vec();
        match tail.kind() {
            HirKind::Literal(_) | HirKind::Class(_) => {
                out.push(self.narrowed(tail, Want::Word(word), false)?);
            }
            HirKind::Concat(subs) => {
                out.extend(subs.iter().cloned());
                return self.last(&out, word, before);
            }
            _ => {
                let ctx = self.before_end(head, before);
                if nullable(tail) && ctx.word().is_none() {
                    return self.split_last(head, |ctx| self.last_of(tail, word, ctx));
                }
                out.push(self.last_of(tail, word, ctx)?);
            }
        }
        Some(joined(out))
    }

    /// A repetition or an alternation whose last character must be `word`, `before` preceding
    /// it.
    fn last_of(&self, hir: &Hir, word: bool, before: Ctx) -> Option<Hir> {
        match hir.kind() {
            HirKind::Alternation(alts) => {
                let arms = alts.iter().map(|alt| self.last(&items(alt), word, before));
                Some(either(arms.collect::<Option<_>>()?))
            }
            HirKind::Repetition(rep) if !nullable(&rep.sub) => {
                let last = self.last(&items(&rep.sub), word, Ctx::Unknown)?;
                let taken = joined(vec![fewer(rep), last]);
                if rep.min > 0 {
                    return Some(taken);
                }
                match before.word() {
                    Some(is) if is == word => Some(either(if rep.greedy {
                        vec![taken, Hir::empty()]
                    } else {
                        vec![Hir::empty(), taken]
                    })),
                    Some(_) => Some(taken),
                    None => None,
                }
            }
            _ => None,
        }
    }

    /// `head` with its last atom, a class, split by word-ness, each half followed by what
    /// `rest` writes after a character of that word-ness.
    fn split_last(&self, head: &[Hir], rest: impl Fn(Ctx) -> Option<Hir>) -> Option<Hir> {
        let (atom, before) = head.split_last()?;
        let HirKind::Class(Class::Unicode(class)) = atom.kind() else {
            return None;
        };
        let mut arms = Vec::new();
        for word in [true, false] {
            let half = Hir::class(Class::Unicode(self.narrow(class, word)));
            arms.push(joined(vec![half, rest(Ctx::Known(word))?]));
        }
        let mut out = before.to_vec();
        out.push(either(arms));
        Some(joined(out))
    }
}

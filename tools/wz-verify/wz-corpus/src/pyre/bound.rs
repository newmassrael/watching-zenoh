// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
//! Python's `\b`, `\B`, the look-arounds one character wide and `$` outside MULTILINE, written with
//! no look-around so the regex crate's automata run them on any text.
//!
//! The crate's `\b` reads its own `\w`, which is not Python's, and the crate has no
//! look-around. Each of these assertions is a condition on the characters beside a place: a
//! boundary on the word-ness of both, `(?=C)` and `(?!C)` on the next one, `(?<=C)` and `(?<!C)` on
//! the one before, with the edge of the text a character of no class. The characters are cut
//! into cells by Python's `\w` and by every look-around's class, so a cell lies wholly inside
//! or outside each of them, and a condition is read from the cells the pattern can put beside
//! the place. Where they are fixed it holds or fails there. Otherwise the atom that reads the
//! character is narrowed to the cells that meet it: a quantified atom gives its first or last
//! count to the condition, and its empty case is kept or dropped by what stands beyond it. For
//! a boundary, where neither side is fixed, the atom before it is taken apart until one is: a
//! class split by word-ness, a repetition's last count taken out of it, a repetition that can
//! read nothing or an alternation turned into alternatives, each followed by its own reading of
//! the rest. A condition on the character before a match is met by consuming it: the pattern is
//! written once per cell, behind a one-character lead and an empty group that marks where the
//! match starts. A condition on the character after a match is consumed after an empty group
//! that marks where it ends, and `$` is `\n?\z` after that mark.
//!
//! Every step keeps the order in which Python's backtracking tries the pattern's paths, so the
//! automata's leftmost-first match is Python's match: a split atom reads one character at one
//! place, where one half at most matches; a quantifier keeps the order of its counts; an
//! alternation keeps the order of its alternatives, each followed by the rest. A group is
//! written as two empty groups, one where it opens and one where it closes, so the rewrite never
//! has to keep a group whole. A pattern whose assertion these steps cannot place has no
//! rewrite.

use regex_syntax::hir::{
    Capture, Class, ClassUnicode, ClassUnicodeRange, Hir, HirKind, Look, Repetition,
};

use super::in_class;

/// What the translation names a look-around's group: the prefix, then its kind and a number. A
/// Python group name is an identifier, which has no dot.
pub(super) const AROUND_GROUP: &str = "wz.around.";

/// The name of the empty group that stands for look-around `i` (its index) in the rewrite.
const AROUND: &str = "wz.around";

/// The most cells a pattern's classes may cut the characters into.
const MOST_CELLS: usize = 64;

/// Characters that may stand on one side of a place: a set of cells and the edge of the text
/// (its start before a place, its end after one).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Chars {
    cells: u64,
    edge: bool,
}

impl Chars {
    const NONE: Chars = Chars {
        cells: 0,
        edge: false,
    };
    const EDGE: Chars = Chars {
        cells: 0,
        edge: true,
    };

    fn cell(index: usize) -> Chars {
        Chars {
            cells: 1 << index,
            edge: false,
        }
    }

    fn or(self, other: Chars) -> Chars {
        Chars {
            cells: self.cells | other.cells,
            edge: self.edge || other.edge,
        }
    }

    fn and(self, other: Chars) -> Chars {
        Chars {
            cells: self.cells & other.cells,
            edge: self.edge && other.edge,
        }
    }

    fn is_empty(self) -> bool {
        self == Chars::NONE
    }

    /// Whether every character here is in `allowed` (`Some(true)`), none is (`Some(false)`), or some
    /// are and some are not.
    fn within(self, allowed: Chars) -> Option<bool> {
        let inside = self.and(allowed);
        if inside == self {
            Some(true)
        } else if inside.is_empty() {
            Some(false)
        } else {
            None
        }
    }
}

/// What the pattern fixes about the character on one side of a place in it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Ctx {
    /// It is one of these.
    Known(Chars),
    /// Past the end of the match: a condition there is met by consuming after the end mark.
    Outside,
    /// No path may end here without consuming.
    Never,
}

impl Ctx {
    /// The start of the text, before a place.
    pub(super) const START: Ctx = Ctx::Known(Chars::EDGE);
    /// The end of the text, where a fullmatch ends: `$` holds there.
    pub(super) const END: Ctx = Ctx::Known(Chars::EDGE);

    fn within(self, allowed: Chars) -> Option<bool> {
        match self {
            Ctx::Known(chars) => chars.within(allowed),
            Ctx::Outside | Ctx::Never => None,
        }
    }
}

/// What the first character a run consumes must be.
#[derive(Clone, Copy, Debug)]
enum Want {
    /// One of these; a path that consumes nothing meets it when what stands past it is.
    In(Chars),
    /// Any: the run must consume.
    Any,
}

/// A look-around one character wide: its direction, whether it is negated, its class, and
/// whether its body also holds at the edge of the text (`\Z`, `$`, `\A`, `^`).
#[derive(Clone, Debug)]
pub(super) struct Around {
    ahead: bool,
    negated: bool,
    class: ClassUnicode,
    edge: bool,
}

impl Around {
    /// The look-around the translation named `kind` (`ahead`, `ahead.not`, `behind`,
    /// `behind.not`, a number after it), with `body`; none when the body is not one character
    /// wide.
    fn new(kind: &str, body: &Hir) -> Option<Around> {
        let (ahead, negated) = match kind.rsplit_once('.')?.0 {
            "ahead" => (true, false),
            "ahead.not" => (true, true),
            "behind" => (false, false),
            "behind.not" => (false, true),
            _ => return None,
        };
        let newline = ClassUnicode::new([ClassUnicodeRange::new('\n', '\n')]);
        let mut class = ClassUnicode::empty();
        let (mut edge, mut dollar) = (false, false);
        let arms = match body.kind() {
            HirKind::Alternation(arms) => arms.as_slice(),
            _ => std::slice::from_ref(body),
        };
        for arm in arms {
            match arm.kind() {
                HirKind::Class(Class::Unicode(set)) => class.union(set),
                HirKind::Literal(lit) => {
                    let text = std::str::from_utf8(&lit.0).ok()?;
                    let mut chars = text.chars();
                    let c = chars.next()?;
                    if chars.next().is_some() {
                        return None;
                    }
                    class.push(ClassUnicodeRange::new(c, c));
                }
                HirKind::Look(Look::End) if ahead => edge = true,
                HirKind::Look(Look::Start) if !ahead => edge = true,
                HirKind::Look(Look::EndLF) if ahead => {
                    edge = true;
                    class.union(&newline);
                }
                HirKind::Look(Look::StartLF) if !ahead => {
                    edge = true;
                    class.union(&newline);
                }
                HirKind::Look(Look::EndCRLF) if ahead => {
                    edge = true;
                    dollar = true;
                }
                _ => return None,
            }
        }
        // Python's `$` also holds before a final newline, which reads past the next character:
        // it is one character wide only where a newline meets the body anyway.
        if dollar && !in_class(&class, '\n') {
            return None;
        }
        Some(Around {
            ahead,
            negated,
            class,
            edge,
        })
    }
}

/// The empty group that stands for look-around `index`.
fn around_mark(index: u32) -> Hir {
    Hir::capture(Capture {
        index,
        name: Some(AROUND.into()),
        sub: Box::new(Hir::empty()),
    })
}

/// The look-around an empty group stands for.
fn around_index(hir: &Hir) -> Option<usize> {
    match hir.kind() {
        HirKind::Capture(group) if group.name.as_deref() == Some(AROUND) => {
            usize::try_from(group.index).ok()
        }
        _ => None,
    }
}

/// The group the translation named for a look-around, and its kind.
fn around_group(group: &Capture) -> Option<&str> {
    group.name.as_deref()?.strip_prefix(AROUND_GROUP)
}

/// The tree with each look-around the translation named as an empty group that stands for it,
/// and the pattern's own groups numbered as Python numbers them; none when a look-around is not
/// one character wide.
pub(super) fn arounds(tree: &Hir) -> Option<(Hir, Vec<Around>)> {
    let mut named = Vec::new();
    around_groups(tree, &mut named);
    let mut found = Vec::new();
    let tree = take_arounds(tree, &named, &mut found)?;
    Some((tree, found))
}

fn around_groups(hir: &Hir, out: &mut Vec<u32>) {
    match hir.kind() {
        HirKind::Capture(group) => {
            if around_group(group).is_some() {
                out.push(group.index);
            }
            around_groups(&group.sub, out);
        }
        HirKind::Concat(subs) | HirKind::Alternation(subs) => {
            subs.iter().for_each(|sub| around_groups(sub, out));
        }
        HirKind::Repetition(rep) => around_groups(&rep.sub, out),
        _ => {}
    }
}

fn take_arounds(hir: &Hir, named: &[u32], found: &mut Vec<Around>) -> Option<Hir> {
    let each = |subs: &[Hir], found: &mut Vec<Around>| -> Option<Vec<Hir>> {
        subs.iter()
            .map(|sub| take_arounds(sub, named, found))
            .collect()
    };
    Some(match hir.kind() {
        HirKind::Capture(group) => {
            if let Some(kind) = around_group(group) {
                found.push(Around::new(kind, &group.sub)?);
                return Some(around_mark(u32::try_from(found.len() - 1).ok()?));
            }
            let before = named.iter().filter(|&&index| index < group.index).count();
            Hir::capture(Capture {
                index: group.index - u32::try_from(before).ok()?,
                name: group.name.clone(),
                sub: Box::new(take_arounds(&group.sub, named, found)?),
            })
        }
        HirKind::Concat(subs) => Hir::concat(each(subs, found)?),
        HirKind::Alternation(subs) => Hir::alternation(each(subs, found)?),
        HirKind::Repetition(rep) => Hir::repetition(Repetition {
            min: rep.min,
            max: rep.max,
            greedy: rep.greedy,
            sub: Box::new(take_arounds(&rep.sub, named, found)?),
        }),
        _ => hir.clone(),
    })
}

/// The number of the pattern's own groups.
pub(super) fn groups(hir: &Hir) -> usize {
    match hir.kind() {
        HirKind::Capture(group) if group.name.as_deref() == Some(AROUND) => 0,
        HirKind::Capture(group) => 1 + groups(&group.sub),
        HirKind::Concat(subs) | HirKind::Alternation(subs) => subs.iter().map(groups).sum(),
        HirKind::Repetition(rep) => groups(&rep.sub),
        _ => 0,
    }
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

/// Empty when `holds`, a failure otherwise.
fn holds(holds: bool) -> Hir {
    if holds {
        Hir::empty()
    } else {
        Hir::fail()
    }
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

/// Whether `hir` holds an assertion this rewrite replaces, or a word assertion it cannot.
fn reads_around(hir: &Hir) -> bool {
    let looks = hir.properties().look_set();
    looks.contains_word() || looks.contains(Look::EndCRLF) || has_around(hir)
}

fn has_around(hir: &Hir) -> bool {
    match hir.kind() {
        HirKind::Capture(group) => group.name.as_deref() == Some(AROUND) || has_around(&group.sub),
        HirKind::Concat(subs) | HirKind::Alternation(subs) => subs.iter().any(has_around),
        HirKind::Repetition(rep) => has_around(&rep.sub),
        _ => false,
    }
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
        HirKind::Capture(group) if group.name.as_deref() == Some(AROUND) => hir.clone(),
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

/// An assertion of the run: a boundary (`true`: `\B`), or a look-around ahead or behind with
/// the characters it lets stand there.
#[derive(Clone, Copy)]
enum Assert {
    Boundary(bool),
    Ahead(Chars),
    Behind(Chars),
}

/// The rewrite of one pattern's assertions, with Python's `\w` under its flags.
pub(super) struct Bounds {
    /// The cells: each lies wholly inside or outside Python's `\w` and each look-around's class.
    cells: Vec<ClassUnicode>,
    /// The cells of word characters.
    words: Chars,
    /// Every character, and the edge.
    any: Chars,
    /// Each look-around's direction and the characters it lets stand on its side.
    arounds: Vec<(bool, Chars)>,
    /// The index of the empty group that marks the end of a match whose next character is read.
    end: u32,
}

impl Bounds {
    /// The rewrite under `word` and `arounds`; none when their classes cut the characters
    /// into more cells than a set holds.
    pub(super) fn new(word: &ClassUnicode, arounds: &[Around], end: u32) -> Option<Bounds> {
        let mut cells = vec![ClassUnicode::new([ClassUnicodeRange::new('\0', char::MAX)])];
        for cut in std::iter::once(word).chain(arounds.iter().map(|around| &around.class)) {
            let mut next = Vec::new();
            for cell in &cells {
                let mut inside = cell.clone();
                inside.intersect(cut);
                let mut outside = cell.clone();
                outside.difference(cut);
                next.extend(
                    [inside, outside]
                        .into_iter()
                        .filter(|part| !part.ranges().is_empty()),
                );
            }
            if next.len() > MOST_CELLS {
                return None;
            }
            cells = next;
        }
        let of = |class: &ClassUnicode| {
            cells
                .iter()
                .enumerate()
                .filter(|(_, cell)| in_class(class, cell.ranges()[0].start()))
                .fold(Chars::NONE, |chars, (i, _)| chars.or(Chars::cell(i)))
        };
        let words = of(word);
        let all = cells
            .iter()
            .enumerate()
            .fold(Chars::NONE, |chars, (i, _)| chars.or(Chars::cell(i)));
        let arounds = arounds
            .iter()
            .map(|around| {
                let inside = Chars {
                    edge: around.edge,
                    ..of(&around.class)
                };
                let outside = Chars {
                    cells: all.cells & !inside.cells,
                    edge: !around.edge,
                };
                (around.ahead, if around.negated { outside } else { inside })
            })
            .collect();
        Some(Bounds {
            cells,
            words,
            any: all.or(Chars::EDGE),
            arounds,
            end,
        })
    }

    /// Each cell's class, with what it fixes about the character before a place it stands
    /// before.
    pub(super) fn leads(&self) -> impl Iterator<Item = (&ClassUnicode, Ctx)> {
        self.cells
            .iter()
            .enumerate()
            .map(|(i, cell)| (cell, Ctx::Known(Chars::cell(i))))
    }

    fn unknown(&self) -> Ctx {
        Ctx::Known(self.any)
    }

    /// Whether these characters are word characters, the edge none.
    fn word(&self, ctx: Ctx) -> Option<bool> {
        ctx.within(self.words)
    }

    /// The characters of word-ness `word`, the edge none.
    fn wordness(&self, word: bool) -> Chars {
        if word {
            self.words
        } else {
            Chars {
                cells: self.any.cells & !self.words.cells,
                edge: true,
            }
        }
    }

    /// The cells `class` holds a character of.
    fn chars_of(&self, class: &ClassUnicode) -> Chars {
        let mut chars = Chars::NONE;
        for (i, cell) in self.cells.iter().enumerate() {
            let mut both = cell.clone();
            both.intersect(class);
            if !both.ranges().is_empty() {
                chars = chars.or(Chars::cell(i));
            }
        }
        chars
    }

    fn char_cell(&self, c: char) -> Chars {
        self.cells
            .iter()
            .position(|cell| in_class(cell, c))
            .map_or(Chars::NONE, Chars::cell)
    }

    /// The characters of `allowed`'s cells.
    fn union(&self, allowed: Chars) -> ClassUnicode {
        let mut out = ClassUnicode::empty();
        for (i, cell) in self.cells.iter().enumerate() {
            if allowed.cells & (1 << i) != 0 {
                out.union(cell);
            }
        }
        out
    }

    /// `class` narrowed to the characters of `allowed`.
    fn narrow(&self, class: &ClassUnicode, allowed: Chars) -> ClassUnicode {
        let mut out = class.clone();
        out.intersect(&self.union(allowed));
        out
    }

    /// What stands before the place after a start assertion: the start of the text, and for a
    /// line's start a newline.
    fn look_before(&self, hir: &Hir) -> Option<Chars> {
        match hir.kind() {
            HirKind::Look(Look::Start) => Some(Chars::EDGE),
            HirKind::Look(Look::StartLF) => Some(self.char_cell('\n').or(Chars::EDGE)),
            HirKind::Look(Look::StartCRLF) => Some(
                self.char_cell('\n')
                    .or(self.char_cell('\r'))
                    .or(Chars::EDGE),
            ),
            _ => None,
        }
    }

    /// What stands after the place before an end assertion: the end of the text, and for a
    /// line's end or Python's `$` a newline.
    fn look_after(&self, hir: &Hir) -> Option<Chars> {
        match hir.kind() {
            HirKind::Look(Look::End) => Some(Chars::EDGE),
            HirKind::Look(Look::EndLF | Look::EndCRLF) => {
                Some(self.char_cell('\n').or(Chars::EDGE))
            }
            _ => None,
        }
    }

    /// The cells of a literal's first (`front`) or last character.
    fn literal_chars(&self, bytes: &[u8], front: bool) -> Option<Chars> {
        let text = std::str::from_utf8(bytes).ok()?;
        let c = if front {
            text.chars().next()
        } else {
            text.chars().next_back()
        }?;
        Some(self.char_cell(c))
    }

    /// What `hir` can read first (`front`) or last, and whether it can read nothing.
    fn edge(&self, hir: &Hir, front: bool) -> (Chars, bool) {
        let every = Chars {
            edge: false,
            ..self.any
        };
        match hir.kind() {
            HirKind::Empty | HirKind::Look(_) => (Chars::NONE, true),
            HirKind::Literal(lit) => (self.literal_chars(&lit.0, front).unwrap_or(every), false),
            HirKind::Class(Class::Unicode(class)) => (self.chars_of(class), false),
            HirKind::Class(Class::Bytes(class)) if class.ranges().is_empty() => {
                (Chars::NONE, false)
            }
            HirKind::Class(Class::Bytes(_)) => (every, false),
            HirKind::Repetition(rep) if rep.max == Some(0) => (Chars::NONE, true),
            HirKind::Repetition(rep) => {
                let (chars, empty) = self.edge(&rep.sub, front);
                (chars, empty || rep.min == 0)
            }
            HirKind::Capture(group) => self.edge(&group.sub, front),
            HirKind::Concat(subs) if front => self.run_edge(subs.iter(), true),
            HirKind::Concat(subs) => self.run_edge(subs.iter().rev(), false),
            HirKind::Alternation(alts) => {
                alts.iter()
                    .fold((Chars::NONE, false), |(chars, empty), alt| {
                        let (next, none) = self.edge(alt, front);
                        (chars.or(next), empty || none)
                    })
            }
        }
    }

    fn run_edge<'h>(&self, run: impl Iterator<Item = &'h Hir>, front: bool) -> (Chars, bool) {
        let mut chars = Chars::NONE;
        for hir in run {
            let (next, empty) = self.edge(hir, front);
            chars = chars.or(next);
            if !empty {
                return (chars, false);
            }
        }
        (chars, true)
    }

    /// What is fixed about a character a run reads at one end when it may also read none,
    /// `beyond` standing past it.
    fn settle(&self, read: Chars, beyond: Ctx) -> Ctx {
        match beyond {
            _ if read.is_empty() => beyond,
            Ctx::Known(chars) => Ctx::Known(read.or(chars)),
            Ctx::Outside | Ctx::Never => self.unknown(),
        }
    }

    /// What is fixed about a character a run reads when it always reads one.
    fn fixed(&self, read: Chars) -> Ctx {
        if read.is_empty() {
            self.unknown()
        } else {
            Ctx::Known(read)
        }
    }

    /// What is fixed about the character before the end of `run`, `before` preceding it.
    fn before_end(&self, run: &[Hir], before: Ctx) -> Ctx {
        let mut chars = Chars::NONE;
        for hir in run.iter().rev() {
            if let Some(start) = self.look_before(hir) {
                return self.settle(chars, Ctx::Known(start));
            }
            let (next, empty) = self.edge(hir, false);
            chars = chars.or(next);
            if !empty {
                return self.fixed(chars);
            }
        }
        self.settle(chars, before)
    }

    /// What is fixed about the character after the start of `run`, `after` following it.
    fn after_start(&self, run: &[Hir], after: Ctx) -> Ctx {
        let mut chars = Chars::NONE;
        for hir in run {
            if let Some(end) = self.look_after(hir) {
                return self.settle(chars, Ctx::Known(end));
            }
            let (next, empty) = self.edge(hir, true);
            chars = chars.or(next);
            if !empty {
                return self.fixed(chars);
            }
        }
        self.settle(chars, after)
    }

    /// `hir`, already `marked`, with no assertion left, read with `before` and `after` beside it;
    /// none when an assertion cannot be placed.
    pub(super) fn rewrite(&self, hir: &Hir, before: Ctx, after: Ctx) -> Option<Hir> {
        let out = self.run(items(hir), before, after)?;
        (!reads_around(&out)).then_some(out)
    }

    /// `hir`'s paths that consume, in their order, rewritten as [`Bounds::rewrite`] does: what
    /// Python's finditer tries at the place of an empty match.
    pub(super) fn consuming(&self, hir: &Hir) -> Option<Hir> {
        self.first(&items(hir), Want::Any, Ctx::Never)
    }

    fn assertion(&self, hir: &Hir) -> Option<Assert> {
        if let Some(negated) = boundary(hir) {
            return Some(Assert::Boundary(negated));
        }
        let &(ahead, allowed) = self.arounds.get(around_index(hir)?)?;
        Some(if ahead {
            Assert::Ahead(allowed)
        } else {
            Assert::Behind(allowed)
        })
    }

    fn run(&self, mut run: Vec<Hir>, before: Ctx, after: Ctx) -> Option<Hir> {
        while let Some((at, assertion)) = run
            .iter()
            .enumerate()
            .find_map(|(i, hir)| Some((i, self.assertion(hir)?)))
        {
            run = match assertion {
                Assert::Boundary(negated) => self.boundary_at(run, at, negated, before, after)?,
                Assert::Ahead(allowed) => {
                    match self.after_start(&run[at + 1..], after).within(allowed) {
                        Some(holds) => self.decided(run, at, holds),
                        None => {
                            let tail = self.first(&run[at + 1..], Want::In(allowed), after)?;
                            let mut head = run[..at].to_vec();
                            head.extend(items(&tail));
                            head
                        }
                    }
                }
                Assert::Behind(allowed) => {
                    match self.before_end(&run[..at], before).within(allowed) {
                        Some(holds) => self.decided(run, at, holds),
                        None => {
                            let mut out = items(&self.last(&run[..at], allowed, before)?);
                            out.extend_from_slice(&run[at + 1..]);
                            out
                        }
                    }
                }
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
                Ctx::Known(Chars::EDGE) => Hir::look(Look::End),
                _ => return None,
            });
        }
        Some(joined(run))
    }

    /// The run with the assertion at `at` gone where it holds, a failure where it does not.
    fn decided(&self, mut run: Vec<Hir>, at: usize, holds: bool) -> Vec<Hir> {
        if !holds {
            return vec![Hir::fail()];
        }
        run.remove(at);
        run
    }

    /// The run with the boundary at `at` placed.
    fn boundary_at(
        &self,
        run: Vec<Hir>,
        at: usize,
        negated: bool,
        before: Ctx,
        after: Ctx,
    ) -> Option<Vec<Hir>> {
        // What one side must be for the other: `\b` holds where they differ, `\B` where
        // they agree.
        let needs = |side: bool| if negated { side } else { !side };
        let prev = self.word(self.before_end(&run[..at], before));
        let next = self.word(self.after_start(&run[at + 1..], after));
        Some(match (prev, next) {
            (Some(prev), Some(next)) => self.decided(run, at, next == needs(prev)),
            (Some(prev), None) => {
                let want = Want::In(self.wordness(needs(prev)));
                let tail = self.first(&run[at + 1..], want, after)?;
                let mut head = run[..at].to_vec();
                head.extend(items(&tail));
                head
            }
            (None, Some(next)) => {
                let head = self.last(&run[..at], self.wordness(needs(next)), before)?;
                let mut out = items(&head);
                out.extend_from_slice(&run[at + 1..]);
                out
            }
            (None, None) => self.split(&run, at, before, after)?,
        })
    }

    /// A group of the run whose own assertions are read with `before` and `after` beside it.
    fn group(&self, hir: &Hir, before: Ctx, after: Ctx) -> Option<Hir> {
        match hir.kind() {
            HirKind::Alternation(alts) => {
                let arms = alts.iter().map(|alt| self.run(items(alt), before, after));
                Some(either(arms.collect::<Option<_>>()?))
            }
            HirKind::Repetition(rep) => {
                // A count follows the one before it or what precedes the repetition.
                let before = self.settle(self.edge(&rep.sub, false).0, before);
                let after = self.settle(self.edge(&rep.sub, true).0, after);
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
                    let half = self.narrow(class, self.wordness(word));
                    let ctx = Ctx::Known(self.chars_of(&half));
                    arms.push(then(
                        Hir::class(Class::Unicode(half)),
                        &[arm(Vec::new(), ctx)?],
                    ));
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
            // Past the end of the text or of a line, what stands there is fixed.
            let after = self.look_after(head).map_or(after, |end| {
                if rest.iter().all(zero_width) {
                    Ctx::Known(end)
                } else {
                    after
                }
            });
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
            (Want::In(allowed), Ctx::Outside) => {
                // The character after the match, or where the edge is let stand, the end of
                // the text.
                let mut past = vec![Hir::class(Class::Unicode(self.union(allowed)))];
                if allowed.edge {
                    past.push(Hir::look(Look::End));
                }
                Some(Hir::concat(vec![mark(self.end), either(past)]))
            }
            (Want::In(allowed), ctx) => ctx.within(allowed).map(holds),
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
        let Want::In(allowed) = want else {
            return Some(hir.clone());
        };
        match hir.kind() {
            HirKind::Literal(lit) => {
                let chars = self.literal_chars(&lit.0, front)?;
                Some(if chars.and(allowed).is_empty() {
                    Hir::fail()
                } else {
                    hir.clone()
                })
            }
            HirKind::Class(Class::Unicode(class)) => {
                Some(Hir::class(Class::Unicode(self.narrow(class, allowed))))
            }
            HirKind::Class(Class::Bytes(class)) if class.ranges().is_empty() => Some(hir.clone()),
            _ => None,
        }
    }

    /// `run` with the last character it consumes narrowed to `allowed`; a path that consumes
    /// nothing meets it by what `before` holds.
    fn last(&self, run: &[Hir], allowed: Chars, before: Ctx) -> Option<Hir> {
        let Some((tail, head)) = run.split_last() else {
            return before.within(allowed).map(holds);
        };
        if let Some(start) = self.look_before(tail) {
            // Before it stands the start of the text, or of a line.
            return start.within(allowed).map(|ok| {
                if ok {
                    joined(run.to_vec())
                } else {
                    Hir::fail()
                }
            });
        }
        if zero_width(tail) {
            return Some(joined(vec![
                self.last(head, allowed, before)?,
                tail.clone(),
            ]));
        }
        let mut out = head.to_vec();
        match tail.kind() {
            HirKind::Literal(_) | HirKind::Class(_) => {
                out.push(self.narrowed(tail, Want::In(allowed), false)?);
            }
            HirKind::Concat(subs) => {
                out.extend(subs.iter().cloned());
                return self.last(&out, allowed, before);
            }
            _ => {
                let ctx = self.before_end(head, before);
                if nullable(tail) && ctx.within(allowed).is_none() {
                    return self.split_last(head, allowed, |ctx| self.last_of(tail, allowed, ctx));
                }
                out.push(self.last_of(tail, allowed, ctx)?);
            }
        }
        Some(joined(out))
    }

    /// A repetition or an alternation whose last character must be in `allowed`, `before`
    /// preceding it.
    fn last_of(&self, hir: &Hir, allowed: Chars, before: Ctx) -> Option<Hir> {
        match hir.kind() {
            HirKind::Alternation(alts) => {
                let arms = alts
                    .iter()
                    .map(|alt| self.last(&items(alt), allowed, before));
                Some(either(arms.collect::<Option<_>>()?))
            }
            HirKind::Repetition(rep) if !nullable(&rep.sub) => {
                let last = self.last(&items(&rep.sub), allowed, self.unknown())?;
                let taken = joined(vec![fewer(rep), last]);
                if rep.min > 0 {
                    return Some(taken);
                }
                match before.within(allowed)? {
                    true => Some(either(if rep.greedy {
                        vec![taken, Hir::empty()]
                    } else {
                        vec![Hir::empty(), taken]
                    })),
                    false => Some(taken),
                }
            }
            _ => None,
        }
    }

    /// `head` with its last atom, a class, split into the characters `allowed` lets stand and
    /// the others, each half followed by what `rest` writes after a character of it.
    fn split_last(
        &self,
        head: &[Hir],
        allowed: Chars,
        rest: impl Fn(Ctx) -> Option<Hir>,
    ) -> Option<Hir> {
        let (atom, before) = head.split_last()?;
        let HirKind::Class(Class::Unicode(class)) = atom.kind() else {
            return None;
        };
        let others = Chars {
            cells: self.any.cells & !allowed.cells,
            edge: false,
        };
        let mut arms = Vec::new();
        for side in [allowed, others] {
            let half = self.narrow(class, side);
            let ctx = Ctx::Known(self.chars_of(&half));
            arms.push(joined(vec![Hir::class(Class::Unicode(half)), rest(ctx)?]));
        }
        let mut out = before.to_vec();
        out.push(either(arms));
        Some(joined(out))
    }
}

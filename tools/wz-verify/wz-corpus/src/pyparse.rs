// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
//! A parser of CPython 3.12's grammar into `ast`: `ast.parse(text)`'s tree, node for node, with
//! each node's position. A node spans the tokens its grammar rule consumed, as CPython's `EXTRA`
//! does, the line structure aside. It follows the PEG grammar's rules in the shape they produce
//! (left-associative operator chains, a parenthesized expression keeping its own position, the
//! literal pieces of adjacent strings merged into one constant at the first piece's line) and is
//! held to CPython by the test that parses every tracked python file with both.

use crate::ast::{BinOpKind, CmpOp, Ctx, Id, Tree, C, K};
use crate::pytok::{tokenize, FPart, Span, Tok, Token};

type R<T> = Result<T, String>;

const KEYWORDS: [&str; 35] = [
    "False", "None", "True", "and", "as", "assert", "async", "await", "break", "class", "continue",
    "def", "del", "elif", "else", "except", "finally", "for", "from", "global", "if", "import",
    "in", "is", "lambda", "nonlocal", "not", "or", "pass", "raise", "return", "try", "while",
    "with", "yield",
];

const LEVELS: [&[(&str, BinOpKind)]; 6] = [
    &[("|", BinOpKind::BitOr)],
    &[("^", BinOpKind::BitXor)],
    &[("&", BinOpKind::BitAnd)],
    &[("<<", BinOpKind::LShift), (">>", BinOpKind::RShift)],
    &[("+", BinOpKind::Add), ("-", BinOpKind::Sub)],
    &[
        ("*", BinOpKind::Mult),
        ("/", BinOpKind::Div),
        ("//", BinOpKind::FloorDiv),
        ("%", BinOpKind::Mod),
        ("@", BinOpKind::MatMult),
    ],
];

const AUGMENTED: [(&str, BinOpKind); 13] = [
    ("+=", BinOpKind::Add),
    ("-=", BinOpKind::Sub),
    ("*=", BinOpKind::Mult),
    ("@=", BinOpKind::MatMult),
    ("/=", BinOpKind::Div),
    ("%=", BinOpKind::Mod),
    ("&=", BinOpKind::BitAnd),
    ("|=", BinOpKind::BitOr),
    ("^=", BinOpKind::BitXor),
    ("<<=", BinOpKind::LShift),
    (">>=", BinOpKind::RShift),
    ("**=", BinOpKind::Pow),
    ("//=", BinOpKind::FloorDiv),
];

fn is_keyword(word: &str) -> bool {
    KEYWORDS.contains(&word)
}

/// `ast.parse(text)`; Err (CPython's SyntaxError or ValueError) when the text is no module.
pub fn parse(text: &str) -> R<Tree> {
    let toks = tokenize(text)?;
    let mut p = Parser {
        toks,
        pos: 0,
        tree: Tree::default(),
    };
    let body = p.file()?;
    p.tree.root = p.tree.add(K::Module { body }, Span::default());
    Ok(p.tree)
}

/// The value of a number literal.
pub fn number_value(text: &str) -> C {
    let s: String = text.chars().filter(|&c| c != '_').collect();
    let lower = s.to_ascii_lowercase();
    if lower.ends_with('j') {
        return C::Complex;
    }
    for (prefix, radix) in [("0x", 16), ("0o", 8), ("0b", 2)] {
        if let Some(digits) = lower.strip_prefix(prefix) {
            return C::Int(i128::from_str_radix(digits, radix).ok());
        }
    }
    if lower.contains(['.', 'e']) {
        return C::Float(lower.parse::<f64>().unwrap_or(f64::NAN));
    }
    C::Int(lower.parse::<i128>().ok())
}

enum Piece {
    Lit(String, Span),
    Node(Id),
}

/// A literal piece, merged into the one before it, which then reaches to its end.
fn push_lit(out: &mut Vec<Piece>, text: &str, span: Span) {
    if let Some(Piece::Lit(t, at)) = out.last_mut() {
        t.push_str(text);
        at.end_line = span.end_line;
        at.end_col = span.end_col;
    } else {
        out.push(Piece::Lit(text.to_string(), span));
    }
}

struct Parser {
    toks: Vec<Token>,
    pos: usize,
    tree: Tree,
}

impl Parser {
    fn tok(&self) -> &Tok {
        &self.toks[self.pos].tok
    }

    fn tok_at(&self, k: usize) -> &Tok {
        &self.toks[(self.pos + k).min(self.toks.len() - 1)].tok
    }

    fn bump(&mut self) {
        if self.pos + 1 < self.toks.len() {
            self.pos += 1;
        }
    }

    fn err(&self, what: &str) -> String {
        format!("line {}: {what}", self.toks[self.pos].span.line)
    }

    fn is_op(&self, op: &str) -> bool {
        matches!(self.tok(), Tok::Op(o) if *o == op)
    }

    fn eat_op(&mut self, op: &str) -> bool {
        let hit = self.is_op(op);
        if hit {
            self.bump();
        }
        hit
    }

    fn expect_op(&mut self, op: &str) -> R<()> {
        if self.eat_op(op) {
            Ok(())
        } else {
            Err(self.err(&format!("expected '{op}'")))
        }
    }

    fn is_kw(&self, word: &str) -> bool {
        matches!(self.tok(), Tok::Name(n) if n == word)
    }

    fn eat_kw(&mut self, word: &str) -> bool {
        let hit = self.is_kw(word);
        if hit {
            self.bump();
        }
        hit
    }

    fn expect_kw(&mut self, word: &str) -> R<()> {
        if self.eat_kw(word) {
            Ok(())
        } else {
            Err(self.err(&format!("expected '{word}'")))
        }
    }

    /// The word of a name token ("" for any other), owned so the parser can move on.
    fn word(&self) -> String {
        match self.tok() {
            Tok::Name(n) => n.clone(),
            _ => String::new(),
        }
    }

    fn name(&mut self) -> R<String> {
        match self.tok() {
            Tok::Name(n) if !is_keyword(n) => {
                let n = n.clone();
                self.bump();
                Ok(n)
            }
            _ => Err(self.err("expected a name")),
        }
    }

    /// A node of the rule that began at token `start`: from that token to the end of the last
    /// one consumed since.
    fn add(&mut self, kind: K, start: usize) -> Id {
        let first = self.toks[start].span;
        let last = self.toks[start..self.pos]
            .iter()
            .rev()
            .find(|t| !matches!(t.tok, Tok::Newline | Tok::Indent | Tok::Dedent | Tok::End))
            .map_or(first, |t| t.span);
        let span = Span {
            line: first.line,
            col: first.col,
            end_line: last.end_line,
            end_col: last.end_col,
        };
        self.tree.add(kind, span)
    }

    fn at_async_for(&self) -> bool {
        self.is_kw("for")
            || (self.is_kw("async") && matches!(self.tok_at(1), Tok::Name(n) if n == "for"))
    }

    fn can_start_expr(&self) -> bool {
        match self.tok() {
            Tok::Name(n) => {
                !is_keyword(n)
                    || matches!(
                        n.as_str(),
                        "None" | "True" | "False" | "lambda" | "not" | "await"
                    )
            }
            Tok::Number(_) | Tok::Str { .. } | Tok::FStr(_) => true,
            Tok::Op(o) => matches!(*o, "(" | "[" | "{" | "-" | "+" | "~" | "*" | "..."),
            _ => false,
        }
    }

    fn set_ctx(&mut self, id: Id, to: Ctx) -> R<()> {
        let mut inner: Vec<Id> = Vec::new();
        let line = self.tree.line(id);
        match &mut self.tree.nodes[id].kind {
            K::Name { ctx, .. } | K::Attribute { ctx, .. } | K::Subscript { ctx, .. } => *ctx = to,
            K::Starred { ctx, value } => {
                *ctx = to;
                inner.push(*value);
            }
            K::List { ctx, elts } | K::Tuple { ctx, elts } => {
                *ctx = to;
                inner.extend(elts.iter().copied());
            }
            _ => return Err(format!("line {line}: cannot assign to expression")),
        }
        for e in inner {
            self.set_ctx(e, to)?;
        }
        Ok(())
    }

    // -- statements -------------------------------------------------------------------------

    fn file(&mut self) -> R<Vec<Id>> {
        let mut body = Vec::new();
        while !matches!(self.tok(), Tok::End) {
            if matches!(self.tok(), Tok::Newline) {
                self.bump();
                continue;
            }
            self.statement(&mut body)?;
        }
        Ok(body)
    }

    fn statement(&mut self, out: &mut Vec<Id>) -> R<()> {
        let start = self.pos;
        if matches!(self.tok(), Tok::Indent) {
            return Err(self.err("unexpected indent"));
        }
        if self.is_op("@") {
            out.push(self.decorated()?);
            return Ok(());
        }
        let compound = match self.word().as_str() {
            "if" => Some(self.if_stmt()?),
            "while" => Some(self.while_stmt()?),
            "for" => Some(self.for_stmt(start, false)?),
            "try" => Some(self.try_stmt()?),
            "with" => Some(self.with_stmt(start, false)?),
            "def" => Some(self.funcdef(start, Vec::new(), false)?),
            "class" => Some(self.classdef(start, Vec::new())?),
            "async" => {
                let next = match self.tok_at(1) {
                    Tok::Name(n) => n.clone(),
                    _ => String::new(),
                };
                self.bump();
                Some(match next.as_str() {
                    "def" => self.funcdef(start, Vec::new(), true)?,
                    "for" => self.for_stmt(start, true)?,
                    "with" => self.with_stmt(start, true)?,
                    _ => return Err(self.err("invalid syntax")),
                })
            }
            "match" => self.try_match()?,
            _ => None,
        };
        match compound {
            Some(id) => out.push(id),
            None => self.simple_stmts(out)?,
        }
        Ok(())
    }

    fn block(&mut self) -> R<Vec<Id>> {
        self.expect_op(":")?;
        let mut body = Vec::new();
        if matches!(self.tok(), Tok::Newline) {
            self.bump();
            if !matches!(self.tok(), Tok::Indent) {
                return Err(self.err("expected an indented block"));
            }
            self.bump();
            while !matches!(self.tok(), Tok::Dedent | Tok::End) {
                self.statement(&mut body)?;
            }
            if matches!(self.tok(), Tok::Dedent) {
                self.bump();
            }
        } else {
            self.simple_stmts(&mut body)?;
        }
        Ok(body)
    }

    fn simple_stmts(&mut self, out: &mut Vec<Id>) -> R<()> {
        loop {
            out.push(self.simple_stmt()?);
            if !self.eat_op(";") || matches!(self.tok(), Tok::Newline | Tok::End) {
                break;
            }
        }
        match self.tok() {
            Tok::Newline => {
                self.bump();
                Ok(())
            }
            Tok::End => Ok(()),
            _ => Err(self.err("invalid syntax")),
        }
    }

    fn rhs(&mut self) -> R<Id> {
        if self.is_kw("yield") {
            self.yield_expr()
        } else {
            self.star_expressions()
        }
    }

    fn simple_stmt(&mut self) -> R<Id> {
        let start = self.pos;
        match self.word().as_str() {
            "pass" => {
                self.bump();
                return Ok(self.add(K::Pass, start));
            }
            "break" => {
                self.bump();
                return Ok(self.add(K::Break, start));
            }
            "continue" => {
                self.bump();
                return Ok(self.add(K::Continue, start));
            }
            "return" => {
                self.bump();
                let value = if self.can_start_expr() {
                    Some(self.star_expressions()?)
                } else {
                    None
                };
                return Ok(self.add(K::Return(value), start));
            }
            "raise" => {
                self.bump();
                let exc = if self.can_start_expr() {
                    Some(self.expression()?)
                } else {
                    None
                };
                let cause = if exc.is_some() && self.eat_kw("from") {
                    Some(self.expression()?)
                } else {
                    None
                };
                return Ok(self.add(K::Raise { exc, cause }, start));
            }
            word @ ("global" | "nonlocal") => {
                self.bump();
                let mut names = vec![self.name()?];
                while self.eat_op(",") {
                    names.push(self.name()?);
                }
                let kind = if word == "global" {
                    K::Global(names)
                } else {
                    K::Nonlocal(names)
                };
                return Ok(self.add(kind, start));
            }
            "del" => {
                self.bump();
                let mut targets = Vec::new();
                loop {
                    let t = self.bitwise_or()?;
                    self.set_ctx(t, Ctx::Del)?;
                    targets.push(t);
                    if !self.eat_op(",") || !self.can_start_expr() {
                        break;
                    }
                }
                return Ok(self.add(K::Delete(targets), start));
            }
            "assert" => {
                self.bump();
                let test = self.expression()?;
                let msg = if self.eat_op(",") {
                    Some(self.expression()?)
                } else {
                    None
                };
                return Ok(self.add(K::Assert { test, msg }, start));
            }
            "import" => return self.import_name(),
            "from" => return self.import_from(),
            "type"
                if matches!(self.tok_at(1), Tok::Name(n) if !is_keyword(n))
                    && matches!(self.tok_at(2), Tok::Op("=" | "[")) =>
            {
                self.bump();
                let name_start = self.pos;
                let id = self.name()?;
                let name = self.add(
                    K::Name {
                        id,
                        ctx: Ctx::Store,
                    },
                    name_start,
                );
                let type_params = if self.is_op("[") {
                    self.type_params()?
                } else {
                    Vec::new()
                };
                self.expect_op("=")?;
                let value = self.expression()?;
                return Ok(self.add(
                    K::TypeAlias {
                        name,
                        type_params,
                        value,
                    },
                    start,
                ));
            }
            _ => {}
        }
        let opened = self.is_op("(");
        let first = self.rhs()?;
        if self.eat_op(":") {
            let simple = !opened && matches!(self.tree.kind(first), K::Name { .. });
            self.set_ctx(first, Ctx::Store)?;
            let annotation = self.expression()?;
            let value = if self.eat_op("=") {
                Some(self.rhs()?)
            } else {
                None
            };
            return Ok(self.add(
                K::AnnAssign {
                    target: first,
                    annotation,
                    value,
                    simple,
                },
                start,
            ));
        }
        if let Tok::Op(o) = self.tok() {
            if let Some(&(_, op)) = AUGMENTED.iter().find(|(s, _)| s == o) {
                self.bump();
                self.set_ctx(first, Ctx::Store)?;
                let value = self.rhs()?;
                return Ok(self.add(
                    K::AugAssign {
                        target: first,
                        op,
                        value,
                    },
                    start,
                ));
            }
        }
        if self.is_op("=") {
            let mut targets = vec![first];
            let value = loop {
                self.expect_op("=")?;
                let v = self.rhs()?;
                if !self.is_op("=") {
                    break v;
                }
                targets.push(v);
            };
            for &t in &targets {
                self.set_ctx(t, Ctx::Store)?;
            }
            return Ok(self.add(K::Assign { targets, value }, start));
        }
        Ok(self.add(K::Expr(first), start))
    }

    fn dotted_name(&mut self) -> R<String> {
        let mut name = self.name()?;
        while self.eat_op(".") {
            name.push('.');
            name.push_str(&self.name()?);
        }
        Ok(name)
    }

    fn import_name(&mut self) -> R<Id> {
        let start = self.pos;
        self.bump();
        let mut names = Vec::new();
        loop {
            let s = self.pos;
            let name = self.dotted_name()?;
            let asname = if self.eat_kw("as") {
                Some(self.name()?)
            } else {
                None
            };
            names.push(self.add(K::Alias { name, asname }, s));
            if !self.eat_op(",") {
                break;
            }
        }
        Ok(self.add(K::Import(names), start))
    }

    fn import_from(&mut self) -> R<Id> {
        let start = self.pos;
        self.bump();
        let mut level = 0;
        loop {
            if self.eat_op(".") {
                level += 1;
            } else if self.eat_op("...") {
                level += 3;
            } else {
                break;
            }
        }
        let module = if self.is_kw("import") {
            None
        } else {
            Some(self.dotted_name()?)
        };
        self.expect_kw("import")?;
        let mut names = Vec::new();
        if self.is_op("*") {
            let s = self.pos;
            self.bump();
            names.push(self.add(
                K::Alias {
                    name: "*".into(),
                    asname: None,
                },
                s,
            ));
        } else {
            let paren = self.eat_op("(");
            loop {
                let s = self.pos;
                let name = self.name()?;
                let asname = if self.eat_kw("as") {
                    Some(self.name()?)
                } else {
                    None
                };
                names.push(self.add(K::Alias { name, asname }, s));
                if !self.eat_op(",") || (paren && self.is_op(")")) {
                    break;
                }
            }
            if paren {
                self.expect_op(")")?;
            }
        }
        Ok(self.add(
            K::ImportFrom {
                module,
                names,
                level,
            },
            start,
        ))
    }

    fn if_stmt(&mut self) -> R<Id> {
        let start = self.pos;
        self.bump();
        let test = self.named_expression()?;
        let body = self.block()?;
        let orelse = if self.is_kw("elif") {
            vec![self.if_stmt()?]
        } else if self.eat_kw("else") {
            self.block()?
        } else {
            Vec::new()
        };
        Ok(self.add(K::If { test, body, orelse }, start))
    }

    fn while_stmt(&mut self) -> R<Id> {
        let start = self.pos;
        self.bump();
        let test = self.named_expression()?;
        let body = self.block()?;
        let orelse = if self.eat_kw("else") {
            self.block()?
        } else {
            Vec::new()
        };
        Ok(self.add(K::While { test, body, orelse }, start))
    }

    fn for_stmt(&mut self, start: usize, is_async: bool) -> R<Id> {
        self.expect_kw("for")?;
        let target = self.star_targets()?;
        self.expect_kw("in")?;
        let iter = self.star_expressions()?;
        let body = self.block()?;
        let orelse = if self.eat_kw("else") {
            self.block()?
        } else {
            Vec::new()
        };
        Ok(self.add(
            K::For {
                target,
                iter,
                body,
                orelse,
                is_async,
            },
            start,
        ))
    }

    fn try_stmt(&mut self) -> R<Id> {
        let start = self.pos;
        self.bump();
        let body = self.block()?;
        let mut handlers = Vec::new();
        let mut star = false;
        while self.is_kw("except") {
            let s = self.pos;
            self.bump();
            if self.eat_op("*") {
                star = true;
            }
            let mut type_ = None;
            let mut name = None;
            if !self.is_op(":") {
                type_ = Some(self.expression()?);
                if self.eat_kw("as") {
                    name = Some(self.name()?);
                }
            }
            let body = self.block()?;
            handlers.push(self.add(K::ExceptHandler { type_, name, body }, s));
        }
        let orelse = if self.eat_kw("else") {
            self.block()?
        } else {
            Vec::new()
        };
        let finalbody = if self.eat_kw("finally") {
            self.block()?
        } else {
            Vec::new()
        };
        if handlers.is_empty() && finalbody.is_empty() {
            return Err(self.err("expected 'except' or 'finally' block"));
        }
        Ok(self.add(
            K::Try {
                body,
                handlers,
                orelse,
                finalbody,
                star,
            },
            start,
        ))
    }

    fn with_item(&mut self) -> R<Id> {
        let start = self.pos;
        let context = self.expression()?;
        let vars = if self.eat_kw("as") {
            let t = self.star_target()?;
            self.set_ctx(t, Ctx::Store)?;
            Some(t)
        } else {
            None
        };
        Ok(self.add(K::WithItem { context, vars }, start))
    }

    fn with_stmt(&mut self, start: usize, is_async: bool) -> R<Id> {
        self.expect_kw("with")?;
        // The grammar tries the parenthesized item list first and falls back to an expression
        // that starts with a parenthesis (`with (a, b) as c:`).
        if self.is_op("(") {
            let (save, nodes) = (self.pos, self.tree.nodes.len());
            match self.parenthesized_items() {
                Ok(items) if self.is_op(":") => {
                    let body = self.block()?;
                    return Ok(self.add(
                        K::With {
                            items,
                            body,
                            is_async,
                        },
                        start,
                    ));
                }
                _ => {
                    self.pos = save;
                    self.tree.nodes.truncate(nodes);
                }
            }
        }
        let mut items = vec![self.with_item()?];
        while self.eat_op(",") {
            items.push(self.with_item()?);
        }
        let body = self.block()?;
        Ok(self.add(
            K::With {
                items,
                body,
                is_async,
            },
            start,
        ))
    }

    fn parenthesized_items(&mut self) -> R<Vec<Id>> {
        self.expect_op("(")?;
        let mut items = vec![self.with_item()?];
        while self.eat_op(",") {
            if self.is_op(")") {
                break;
            }
            items.push(self.with_item()?);
        }
        self.expect_op(")")?;
        Ok(items)
    }

    fn decorated(&mut self) -> R<Id> {
        let mut decorators = Vec::new();
        while self.eat_op("@") {
            decorators.push(self.named_expression()?);
            if !matches!(self.tok(), Tok::Newline) {
                return Err(self.err("expected a new line after a decorator"));
            }
            self.bump();
        }
        let start = self.pos;
        match self.word().as_str() {
            "def" => self.funcdef(start, decorators, false),
            "async" => {
                self.bump();
                self.funcdef(start, decorators, true)
            }
            "class" => self.classdef(start, decorators),
            _ => Err(self.err("expected a definition after a decorator")),
        }
    }

    fn type_params(&mut self) -> R<Vec<Id>> {
        self.expect_op("[")?;
        let mut out = Vec::new();
        while !self.is_op("]") {
            let s = self.pos;
            let id = if self.eat_op("*") {
                let n = self.name()?;
                self.add(K::TypeVarTuple(n), s)
            } else if self.eat_op("**") {
                let n = self.name()?;
                self.add(K::ParamSpec(n), s)
            } else {
                let name = self.name()?;
                let bound = if self.eat_op(":") {
                    Some(self.expression()?)
                } else {
                    None
                };
                self.add(K::TypeVar { name, bound }, s)
            };
            out.push(id);
            if !self.eat_op(",") {
                break;
            }
        }
        self.expect_op("]")?;
        Ok(out)
    }

    fn funcdef(&mut self, start: usize, decorators: Vec<Id>, is_async: bool) -> R<Id> {
        self.expect_kw("def")?;
        let name = self.name()?;
        let type_params = if self.is_op("[") {
            self.type_params()?
        } else {
            Vec::new()
        };
        self.expect_op("(")?;
        let args = self.params(true, ")")?;
        self.expect_op(")")?;
        let returns = if self.eat_op("->") {
            Some(self.expression()?)
        } else {
            None
        };
        let body = self.block()?;
        Ok(self.add(
            K::FunctionDef {
                name,
                args,
                body,
                decorators,
                returns,
                type_params,
                is_async,
            },
            start,
        ))
    }

    fn classdef(&mut self, start: usize, decorators: Vec<Id>) -> R<Id> {
        self.expect_kw("class")?;
        let name = self.name()?;
        let type_params = if self.is_op("[") {
            self.type_params()?
        } else {
            Vec::new()
        };
        let (bases, keywords) = if self.is_op("(") {
            self.arguments()?
        } else {
            (Vec::new(), Vec::new())
        };
        let body = self.block()?;
        Ok(self.add(
            K::ClassDef {
                name,
                bases,
                keywords,
                body,
                decorators,
                type_params,
            },
            start,
        ))
    }

    fn param(&mut self, annotated: bool, starred: bool) -> R<Id> {
        let start = self.pos;
        let name = self.name()?;
        let annotation = if annotated && self.eat_op(":") {
            Some(if starred {
                self.star_expression()?
            } else {
                self.expression()?
            })
        } else {
            None
        };
        Ok(self.add(K::Arg { name, annotation }, start))
    }

    /// A `def`'s parameters (annotated) or a `lambda`'s, up to `close`.
    fn params(&mut self, annotated: bool, close: &str) -> R<Id> {
        let start = self.pos;
        let (mut posonly, mut args, mut defaults, mut kwonly, mut kw_defaults) =
            (Vec::new(), Vec::new(), Vec::new(), Vec::new(), Vec::new());
        let (mut vararg, mut kwarg) = (None, None);
        let mut star = false;
        while !self.is_op(close) {
            if self.eat_op("/") {
                posonly.append(&mut args);
            } else if self.eat_op("**") {
                kwarg = Some(self.param(annotated, false)?);
            } else if self.eat_op("*") {
                star = true;
                if !self.is_op(",") && !self.is_op(close) {
                    vararg = Some(self.param(annotated, true)?);
                }
            } else {
                let a = self.param(annotated, false)?;
                let d = if self.eat_op("=") {
                    Some(self.expression()?)
                } else {
                    None
                };
                if star {
                    kwonly.push(a);
                    kw_defaults.push(d);
                } else {
                    args.push(a);
                    defaults.extend(d);
                }
            }
            if !self.eat_op(",") {
                break;
            }
        }
        Ok(self.add(
            K::Arguments {
                posonly,
                args,
                vararg,
                kwonly,
                kw_defaults,
                kwarg,
                defaults,
            },
            start,
        ))
    }

    // -- match ------------------------------------------------------------------------------

    fn try_match(&mut self) -> R<Option<Id>> {
        let (save, nodes) = (self.pos, self.tree.nodes.len());
        match self.match_stmt() {
            Ok(id) => Ok(Some(id)),
            Err(_) => {
                self.pos = save;
                self.tree.nodes.truncate(nodes);
                Ok(None)
            }
        }
    }

    fn match_stmt(&mut self) -> R<Id> {
        let start = self.pos;
        self.bump();
        let s = self.pos;
        let first = self.star_named_expression()?;
        let subject = if self.is_op(",") {
            let mut elts = vec![first];
            while self.eat_op(",") {
                if self.is_op(":") {
                    break;
                }
                elts.push(self.star_named_expression()?);
            }
            self.add(
                K::Tuple {
                    elts,
                    ctx: Ctx::Load,
                },
                s,
            )
        } else {
            first
        };
        self.expect_op(":")?;
        if !matches!(self.tok(), Tok::Newline) || !matches!(self.tok_at(1), Tok::Indent) {
            return Err(self.err("expected an indented block of cases"));
        }
        self.bump();
        self.bump();
        let mut cases = Vec::new();
        while self.is_kw("case") {
            let cs = self.pos;
            self.bump();
            let pattern = self.patterns()?;
            let guard = if self.eat_kw("if") {
                Some(self.named_expression()?)
            } else {
                None
            };
            let body = self.block()?;
            cases.push(self.add(
                K::MatchCase {
                    pattern,
                    guard,
                    body,
                },
                cs,
            ));
        }
        if cases.is_empty() {
            return Err(self.err("expected 'case'"));
        }
        if matches!(self.tok(), Tok::Dedent) {
            self.bump();
        }
        Ok(self.add(K::Match { subject, cases }, start))
    }

    fn patterns(&mut self) -> R<Id> {
        let start = self.pos;
        let first = self.maybe_star_pattern()?;
        if !self.is_op(",") {
            if matches!(self.tree.kind(first), K::MatchStar(_)) {
                return Ok(self.add(K::MatchSequence(vec![first]), start));
            }
            return Ok(first);
        }
        let mut elts = vec![first];
        while self.eat_op(",") {
            if self.is_op(":") || self.is_kw("if") {
                break;
            }
            elts.push(self.maybe_star_pattern()?);
        }
        Ok(self.add(K::MatchSequence(elts), start))
    }

    fn maybe_star_pattern(&mut self) -> R<Id> {
        let start = self.pos;
        if self.eat_op("*") {
            let n = self.name()?;
            return Ok(self.add(K::MatchStar(if n == "_" { None } else { Some(n) }), start));
        }
        self.pattern()
    }

    fn pattern(&mut self) -> R<Id> {
        let start = self.pos;
        let first = self.closed_pattern()?;
        let p = if self.is_op("|") {
            let mut alts = vec![first];
            while self.eat_op("|") {
                alts.push(self.closed_pattern()?);
            }
            self.add(K::MatchOr(alts), start)
        } else {
            first
        };
        if self.eat_kw("as") {
            let name = self.name()?;
            return Ok(self.add(
                K::MatchAs {
                    pattern: Some(p),
                    name: Some(name),
                },
                start,
            ));
        }
        Ok(p)
    }

    fn sequence_pattern(&mut self, close: &str, start: usize) -> R<Id> {
        let mut elts = Vec::new();
        while !self.is_op(close) {
            elts.push(self.maybe_star_pattern()?);
            if !self.eat_op(",") {
                break;
            }
        }
        self.expect_op(close)?;
        Ok(self.add(K::MatchSequence(elts), start))
    }

    fn closed_pattern(&mut self) -> R<Id> {
        let start = self.pos;
        match self.tok().clone() {
            Tok::Number(_) | Tok::Op("-") | Tok::Str { .. } | Tok::FStr(_) => {
                let v = self.binary(4)?;
                Ok(self.add(K::MatchValue(v), start))
            }
            Tok::Name(n) if matches!(n.as_str(), "None" | "True" | "False") => {
                self.bump();
                let c = match n.as_str() {
                    "None" => C::None,
                    "True" => C::True,
                    _ => C::False,
                };
                Ok(self.add(K::MatchSingleton(c), start))
            }
            Tok::Name(n) => {
                if n == "_" && !self.is_dotted_or_called() {
                    self.bump();
                    return Ok(self.add(
                        K::MatchAs {
                            pattern: None,
                            name: None,
                        },
                        start,
                    ));
                }
                if !self.is_dotted_or_called() {
                    let name = self.name()?;
                    return Ok(self.add(
                        K::MatchAs {
                            pattern: None,
                            name: Some(name),
                        },
                        start,
                    ));
                }
                let id = self.name()?;
                let mut value = self.add(K::Name { id, ctx: Ctx::Load }, start);
                while self.eat_op(".") {
                    let attr = self.name()?;
                    value = self.add(
                        K::Attribute {
                            value,
                            attr,
                            ctx: Ctx::Load,
                        },
                        start,
                    );
                }
                if !self.eat_op("(") {
                    return Ok(self.add(K::MatchValue(value), start));
                }
                let (mut patterns, mut kwd_attrs, mut kwd_patterns) =
                    (Vec::new(), Vec::new(), Vec::new());
                while !self.is_op(")") {
                    if matches!(self.tok(), Tok::Name(_)) && matches!(self.tok_at(1), Tok::Op("="))
                    {
                        kwd_attrs.push(self.name()?);
                        self.bump();
                        kwd_patterns.push(self.pattern()?);
                    } else {
                        patterns.push(self.pattern()?);
                    }
                    if !self.eat_op(",") {
                        break;
                    }
                }
                self.expect_op(")")?;
                Ok(self.add(
                    K::MatchClass {
                        cls: value,
                        patterns,
                        kwd_attrs,
                        kwd_patterns,
                    },
                    start,
                ))
            }
            Tok::Op("(") => {
                self.bump();
                if self.eat_op(")") {
                    return Ok(self.add(K::MatchSequence(Vec::new()), start));
                }
                let first = self.maybe_star_pattern()?;
                if self.eat_op(")") {
                    if matches!(self.tree.kind(first), K::MatchStar(_)) {
                        return Ok(self.add(K::MatchSequence(vec![first]), start));
                    }
                    return Ok(first);
                }
                self.expect_op(",")?;
                let mut elts = vec![first];
                while !self.is_op(")") {
                    elts.push(self.maybe_star_pattern()?);
                    if !self.eat_op(",") {
                        break;
                    }
                }
                self.expect_op(")")?;
                Ok(self.add(K::MatchSequence(elts), start))
            }
            Tok::Op("[") => {
                self.bump();
                self.sequence_pattern("]", start)
            }
            Tok::Op("{") => {
                self.bump();
                let (mut keys, mut patterns, mut rest) = (Vec::new(), Vec::new(), None);
                while !self.is_op("}") {
                    if self.eat_op("**") {
                        rest = Some(self.name()?);
                    } else {
                        keys.push(self.binary(4)?);
                        self.expect_op(":")?;
                        patterns.push(self.pattern()?);
                    }
                    if !self.eat_op(",") {
                        break;
                    }
                }
                self.expect_op("}")?;
                Ok(self.add(
                    K::MatchMapping {
                        keys,
                        patterns,
                        rest,
                    },
                    start,
                ))
            }
            _ => Err(self.err("invalid pattern")),
        }
    }

    fn is_dotted_or_called(&self) -> bool {
        matches!(self.tok_at(1), Tok::Op("." | "("))
    }

    // -- expressions ------------------------------------------------------------------------

    fn star_expressions(&mut self) -> R<Id> {
        let start = self.pos;
        let first = self.star_expression()?;
        if !self.is_op(",") {
            return Ok(first);
        }
        let mut elts = vec![first];
        while self.eat_op(",") {
            if !self.can_start_expr() {
                break;
            }
            elts.push(self.star_expression()?);
        }
        Ok(self.add(
            K::Tuple {
                elts,
                ctx: Ctx::Load,
            },
            start,
        ))
    }

    fn star_expression(&mut self) -> R<Id> {
        let start = self.pos;
        if self.eat_op("*") {
            let value = self.bitwise_or()?;
            return Ok(self.add(
                K::Starred {
                    value,
                    ctx: Ctx::Load,
                },
                start,
            ));
        }
        self.expression()
    }

    fn star_named_expression(&mut self) -> R<Id> {
        let start = self.pos;
        if self.eat_op("*") {
            let value = self.bitwise_or()?;
            return Ok(self.add(
                K::Starred {
                    value,
                    ctx: Ctx::Load,
                },
                start,
            ));
        }
        self.named_expression()
    }

    fn named_expression(&mut self) -> R<Id> {
        if matches!(self.tok(), Tok::Name(n) if !is_keyword(n))
            && matches!(self.tok_at(1), Tok::Op(":="))
        {
            let start = self.pos;
            let id = self.name()?;
            let target = self.add(
                K::Name {
                    id,
                    ctx: Ctx::Store,
                },
                start,
            );
            self.bump();
            let value = self.expression()?;
            return Ok(self.add(K::NamedExpr { target, value }, start));
        }
        self.expression()
    }

    fn expression(&mut self) -> R<Id> {
        if self.is_kw("lambda") {
            return self.lambdef();
        }
        let start = self.pos;
        let body = self.disjunction()?;
        if self.eat_kw("if") {
            let test = self.disjunction()?;
            self.expect_kw("else")?;
            let orelse = self.expression()?;
            return Ok(self.add(K::IfExp { test, body, orelse }, start));
        }
        Ok(body)
    }

    fn lambdef(&mut self) -> R<Id> {
        let start = self.pos;
        self.bump();
        let args = self.params(false, ":")?;
        self.expect_op(":")?;
        let body = self.expression()?;
        Ok(self.add(K::Lambda { args, body }, start))
    }

    fn yield_expr(&mut self) -> R<Id> {
        let start = self.pos;
        self.expect_kw("yield")?;
        if self.eat_kw("from") {
            let v = self.expression()?;
            return Ok(self.add(K::YieldFrom(v), start));
        }
        let v = if self.can_start_expr() {
            Some(self.star_expressions()?)
        } else {
            None
        };
        Ok(self.add(K::Yield(v), start))
    }

    fn bool_chain(&mut self, word: &str, next: fn(&mut Parser) -> R<Id>) -> R<Id> {
        let start = self.pos;
        let first = next(self)?;
        if !self.is_kw(word) {
            return Ok(first);
        }
        let mut values = vec![first];
        while self.eat_kw(word) {
            values.push(next(self)?);
        }
        Ok(self.add(K::BoolOp { values }, start))
    }

    fn disjunction(&mut self) -> R<Id> {
        self.bool_chain("or", Parser::conjunction)
    }

    fn conjunction(&mut self) -> R<Id> {
        self.bool_chain("and", Parser::inversion)
    }

    fn inversion(&mut self) -> R<Id> {
        let start = self.pos;
        if self.eat_kw("not") {
            let operand = self.inversion()?;
            return Ok(self.add(K::UnaryOp { operand }, start));
        }
        self.comparison()
    }

    fn comparison(&mut self) -> R<Id> {
        let start = self.pos;
        let left = self.bitwise_or()?;
        let (mut ops, mut comparators) = (Vec::new(), Vec::new());
        loop {
            let next_word = |k: usize| match self.tok_at(k) {
                Tok::Name(n) => n.as_str(),
                _ => "",
            };
            let (op, width) = match self.tok() {
                Tok::Op("==") => (CmpOp::Eq, 1),
                Tok::Op("!=") => (CmpOp::NotEq, 1),
                Tok::Op("<") => (CmpOp::Lt, 1),
                Tok::Op("<=") => (CmpOp::LtE, 1),
                Tok::Op(">") => (CmpOp::Gt, 1),
                Tok::Op(">=") => (CmpOp::GtE, 1),
                Tok::Name(n) if n == "in" => (CmpOp::In, 1),
                Tok::Name(n) if n == "is" && next_word(1) == "not" => (CmpOp::IsNot, 2),
                Tok::Name(n) if n == "is" => (CmpOp::Is, 1),
                Tok::Name(n) if n == "not" && next_word(1) == "in" => (CmpOp::NotIn, 2),
                _ => break,
            };
            for _ in 0..width {
                self.bump();
            }
            ops.push(op);
            comparators.push(self.bitwise_or()?);
        }
        if ops.is_empty() {
            return Ok(left);
        }
        Ok(self.add(
            K::Compare {
                left,
                ops,
                comparators,
            },
            start,
        ))
    }

    fn bitwise_or(&mut self) -> R<Id> {
        self.binary(0)
    }

    fn binary(&mut self, level: usize) -> R<Id> {
        if level == LEVELS.len() {
            return self.factor();
        }
        let start = self.pos;
        let mut left = self.binary(level + 1)?;
        while let Tok::Op(o) = self.tok() {
            let Some(&(_, op)) = LEVELS[level].iter().find(|(s, _)| s == o) else {
                break;
            };
            self.bump();
            let right = self.binary(level + 1)?;
            left = self.add(K::BinOp { left, op, right }, start);
        }
        Ok(left)
    }

    fn factor(&mut self) -> R<Id> {
        let start = self.pos;
        if matches!(self.tok(), Tok::Op("+" | "-" | "~")) {
            self.bump();
            let operand = self.factor()?;
            return Ok(self.add(K::UnaryOp { operand }, start));
        }
        let base = if self.eat_kw("await") {
            let v = self.primary()?;
            self.add(K::Await(v), start)
        } else {
            self.primary()?
        };
        if self.eat_op("**") {
            let right = self.factor()?;
            return Ok(self.add(
                K::BinOp {
                    left: base,
                    op: BinOpKind::Pow,
                    right,
                },
                start,
            ));
        }
        Ok(base)
    }

    fn primary(&mut self) -> R<Id> {
        let start = self.pos;
        let mut e = self.atom()?;
        loop {
            if self.eat_op(".") {
                let attr = self.name()?;
                e = self.add(
                    K::Attribute {
                        value: e,
                        attr,
                        ctx: Ctx::Load,
                    },
                    start,
                );
            } else if self.is_op("(") {
                let (args, keywords) = self.arguments()?;
                e = self.add(
                    K::Call {
                        func: e,
                        args,
                        keywords,
                    },
                    start,
                );
            } else if self.eat_op("[") {
                let slice = self.slices()?;
                self.expect_op("]")?;
                e = self.add(
                    K::Subscript {
                        value: e,
                        slice,
                        ctx: Ctx::Load,
                    },
                    start,
                );
            } else {
                break;
            }
        }
        Ok(e)
    }

    /// A call's parenthesized arguments (or a class's bases): positional and keyword.
    fn arguments(&mut self) -> R<(Vec<Id>, Vec<Id>)> {
        let paren = self.pos;
        self.expect_op("(")?;
        let (mut args, mut keywords) = (Vec::new(), Vec::new());
        while !self.is_op(")") {
            let s = self.pos;
            if self.eat_op("*") {
                let value = self.expression()?;
                args.push(self.add(
                    K::Starred {
                        value,
                        ctx: Ctx::Load,
                    },
                    s,
                ));
            } else if self.eat_op("**") {
                let value = self.expression()?;
                keywords.push(self.add(K::Keyword { arg: None, value }, s));
            } else if matches!(self.tok(), Tok::Name(n) if !is_keyword(n))
                && matches!(self.tok_at(1), Tok::Op("="))
            {
                let arg = self.name()?;
                self.bump();
                let value = self.expression()?;
                keywords.push(self.add(
                    K::Keyword {
                        arg: Some(arg),
                        value,
                    },
                    s,
                ));
            } else {
                let e = self.named_expression()?;
                if self.at_async_for() {
                    // The sole argument's parentheses are the generator's own.
                    let generators = self.comprehensions()?;
                    self.expect_op(")")?;
                    args.push(self.add(K::GeneratorExp { elt: e, generators }, paren));
                    return Ok((args, keywords));
                } else {
                    args.push(e);
                }
            }
            if !self.eat_op(",") {
                break;
            }
        }
        self.expect_op(")")?;
        Ok((args, keywords))
    }

    fn slices(&mut self) -> R<Id> {
        let start = self.pos;
        let first = self.slice()?;
        if !self.is_op(",") {
            return Ok(first);
        }
        let mut elts = vec![first];
        while self.eat_op(",") {
            if self.is_op("]") {
                break;
            }
            elts.push(self.slice()?);
        }
        Ok(self.add(
            K::Tuple {
                elts,
                ctx: Ctx::Load,
            },
            start,
        ))
    }

    fn slice(&mut self) -> R<Id> {
        let start = self.pos;
        if self.eat_op("*") {
            let value = self.bitwise_or()?;
            return Ok(self.add(
                K::Starred {
                    value,
                    ctx: Ctx::Load,
                },
                start,
            ));
        }
        let lower = if self.is_op(":") {
            None
        } else {
            let e = self.named_expression()?;
            if !self.is_op(":") {
                return Ok(e);
            }
            Some(e)
        };
        self.expect_op(":")?;
        let ends = |p: &Parser| p.is_op(":") || p.is_op(",") || p.is_op("]");
        let upper = if ends(self) {
            None
        } else {
            Some(self.expression()?)
        };
        let step = if self.eat_op(":") && !(self.is_op(",") || self.is_op("]")) {
            Some(self.expression()?)
        } else {
            None
        };
        Ok(self.add(K::Slice { lower, upper, step }, start))
    }

    fn comprehensions(&mut self) -> R<Vec<Id>> {
        let mut out = Vec::new();
        while self.at_async_for() {
            let start = self.pos;
            let is_async = self.eat_kw("async");
            self.expect_kw("for")?;
            let target = self.star_targets()?;
            self.expect_kw("in")?;
            let iter = self.disjunction()?;
            let mut ifs = Vec::new();
            while self.eat_kw("if") {
                ifs.push(self.disjunction()?);
            }
            out.push(self.add(
                K::Comprehension {
                    target,
                    iter,
                    ifs,
                    is_async,
                },
                start,
            ));
        }
        Ok(out)
    }

    fn star_target(&mut self) -> R<Id> {
        let start = self.pos;
        if self.eat_op("*") {
            let value = self.star_target()?;
            return Ok(self.add(
                K::Starred {
                    value,
                    ctx: Ctx::Store,
                },
                start,
            ));
        }
        self.bitwise_or()
    }

    fn star_targets(&mut self) -> R<Id> {
        let start = self.pos;
        let first = self.star_target()?;
        let target = if self.is_op(",") {
            let mut elts = vec![first];
            while self.eat_op(",") {
                if !self.can_start_expr() {
                    break;
                }
                elts.push(self.star_target()?);
            }
            self.add(
                K::Tuple {
                    elts,
                    ctx: Ctx::Store,
                },
                start,
            )
        } else {
            first
        };
        self.set_ctx(target, Ctx::Store)?;
        Ok(target)
    }

    fn atom(&mut self) -> R<Id> {
        let start = self.pos;
        match self.tok() {
            Tok::Name(n) => {
                let kind = match n.as_str() {
                    "True" => K::Constant(C::True),
                    "False" => K::Constant(C::False),
                    "None" => K::Constant(C::None),
                    w if is_keyword(w) => return Err(self.err("invalid syntax")),
                    w => K::Name {
                        id: w.to_string(),
                        ctx: Ctx::Load,
                    },
                };
                self.bump();
                Ok(self.add(kind, start))
            }
            Tok::Number(t) => {
                let c = number_value(t);
                self.bump();
                Ok(self.add(K::Constant(c), start))
            }
            Tok::Str { .. } | Tok::FStr(_) => self.strings(),
            Tok::Op("(") => self.paren(),
            Tok::Op("[") => self.list(),
            Tok::Op("{") => self.brace(),
            Tok::Op("...") => {
                self.bump();
                Ok(self.add(K::Constant(C::Ellipsis), start))
            }
            _ => Err(self.err("invalid syntax")),
        }
    }

    fn paren(&mut self) -> R<Id> {
        let start = self.pos;
        self.bump();
        if self.eat_op(")") {
            return Ok(self.add(
                K::Tuple {
                    elts: Vec::new(),
                    ctx: Ctx::Load,
                },
                start,
            ));
        }
        if self.is_kw("yield") {
            let y = self.yield_expr()?;
            self.expect_op(")")?;
            return Ok(y);
        }
        let first = self.star_named_expression()?;
        if self.at_async_for() {
            let generators = self.comprehensions()?;
            self.expect_op(")")?;
            return Ok(self.add(
                K::GeneratorExp {
                    elt: first,
                    generators,
                },
                start,
            ));
        }
        if self.eat_op(")") {
            return Ok(first);
        }
        let mut elts = vec![first];
        while self.eat_op(",") {
            if self.is_op(")") {
                break;
            }
            elts.push(self.star_named_expression()?);
        }
        self.expect_op(")")?;
        Ok(self.add(
            K::Tuple {
                elts,
                ctx: Ctx::Load,
            },
            start,
        ))
    }

    fn list(&mut self) -> R<Id> {
        let start = self.pos;
        self.bump();
        if self.eat_op("]") {
            return Ok(self.add(
                K::List {
                    elts: Vec::new(),
                    ctx: Ctx::Load,
                },
                start,
            ));
        }
        let first = self.star_named_expression()?;
        if self.at_async_for() {
            let generators = self.comprehensions()?;
            self.expect_op("]")?;
            return Ok(self.add(
                K::ListComp {
                    elt: first,
                    generators,
                },
                start,
            ));
        }
        let mut elts = vec![first];
        while self.eat_op(",") {
            if self.is_op("]") {
                break;
            }
            elts.push(self.star_named_expression()?);
        }
        self.expect_op("]")?;
        Ok(self.add(
            K::List {
                elts,
                ctx: Ctx::Load,
            },
            start,
        ))
    }

    fn brace(&mut self) -> R<Id> {
        let start = self.pos;
        self.bump();
        if self.eat_op("}") {
            return Ok(self.add(
                K::Dict {
                    keys: Vec::new(),
                    values: Vec::new(),
                },
                start,
            ));
        }
        if self.eat_op("**") {
            let v = self.bitwise_or()?;
            return self.dict_rest(start, vec![None], vec![v]);
        }
        let first = self.star_named_expression()?;
        if self.eat_op(":") {
            let value = self.expression()?;
            if self.at_async_for() {
                let generators = self.comprehensions()?;
                self.expect_op("}")?;
                return Ok(self.add(
                    K::DictComp {
                        key: first,
                        value,
                        generators,
                    },
                    start,
                ));
            }
            return self.dict_rest(start, vec![Some(first)], vec![value]);
        }
        if self.at_async_for() {
            let generators = self.comprehensions()?;
            self.expect_op("}")?;
            return Ok(self.add(
                K::SetComp {
                    elt: first,
                    generators,
                },
                start,
            ));
        }
        let mut elts = vec![first];
        while self.eat_op(",") {
            if self.is_op("}") {
                break;
            }
            elts.push(self.star_named_expression()?);
        }
        self.expect_op("}")?;
        Ok(self.add(K::Set(elts), start))
    }

    fn dict_rest(&mut self, start: usize, mut keys: Vec<Option<Id>>, mut values: Vec<Id>) -> R<Id> {
        while self.eat_op(",") {
            if self.is_op("}") {
                break;
            }
            if self.eat_op("**") {
                keys.push(None);
                values.push(self.bitwise_or()?);
            } else {
                let k = self.expression()?;
                self.expect_op(":")?;
                keys.push(Some(k));
                values.push(self.expression()?);
            }
        }
        self.expect_op("}")?;
        Ok(self.add(K::Dict { keys, values }, start))
    }

    /// Adjacent string literals: one `Constant` when none is an f-string, else one `JoinedStr`
    /// whose adjacent literal pieces are merged, from the first one's start to the last one's end
    /// (a plain literal spans its quotes, an f-string's piece only its text).
    fn strings(&mut self) -> R<Id> {
        let start = self.pos;
        let mut toks = Vec::new();
        while matches!(self.tok(), Tok::Str { .. } | Tok::FStr(_)) {
            toks.push(self.toks[self.pos].clone());
            self.bump();
        }
        let bytes = toks
            .iter()
            .filter(|t| matches!(t.tok, Tok::Str { bytes: true, .. }))
            .count();
        if bytes > 0 {
            if bytes != toks.len() {
                return Err(self.err("cannot mix bytes and nonbytes literals"));
            }
            return Ok(self.add(K::Constant(C::Bytes), start));
        }
        if !toks.iter().any(|t| matches!(t.tok, Tok::FStr(_))) {
            let value: String = toks
                .iter()
                .map(|t| {
                    if let Tok::Str { value, .. } = &t.tok {
                        value.as_str()
                    } else {
                        ""
                    }
                })
                .collect();
            return Ok(self.add(K::Constant(C::Str(value)), start));
        }
        let mut pieces = Vec::new();
        for t in toks {
            match t.tok {
                Tok::Str { value, .. } => push_lit(&mut pieces, &value, t.span),
                Tok::FStr(parts) => self.fparts(parts, &mut pieces)?,
                _ => {}
            }
        }
        let values = self.finish(pieces);
        Ok(self.add(K::JoinedStr(values), start))
    }

    fn fparts(&mut self, parts: Vec<FPart>, out: &mut Vec<Piece>) -> R<()> {
        for part in parts {
            match part {
                FPart::Lit { text, span } => push_lit(out, &text, span),
                FPart::Field(f) => {
                    if let Some((debug, span)) = &f.debug {
                        push_lit(out, debug, *span);
                    }
                    let value = self.field_expr(f.tokens)?;
                    let format_spec = match f.spec {
                        Some((parts, span)) => {
                            let mut spec = Vec::new();
                            self.fparts(parts, &mut spec)?;
                            let values = self.finish(spec);
                            Some(self.tree.add(K::JoinedStr(values), span))
                        }
                        None => None,
                    };
                    let fv = self.tree.add(
                        K::FormattedValue {
                            value,
                            conversion: f.conversion,
                            format_spec,
                        },
                        f.span,
                    );
                    out.push(Piece::Node(fv));
                }
            }
        }
        Ok(())
    }

    /// The literal pieces become constants; an empty one is left out (CPython keeps one after a
    /// nested field that ends a format spec, which no reader of the tree tells apart).
    fn finish(&mut self, pieces: Vec<Piece>) -> Vec<Id> {
        let mut out = Vec::new();
        for p in pieces {
            match p {
                Piece::Lit(text, _) if text.is_empty() => {}
                Piece::Lit(text, span) => out.push(self.tree.add(K::Constant(C::Str(text)), span)),
                Piece::Node(id) => out.push(id),
            }
        }
        out
    }

    /// A replacement field's expression, parsed from its own tokens.
    fn field_expr(&mut self, tokens: Vec<Token>) -> R<Id> {
        let saved = std::mem::replace(&mut self.toks, tokens);
        let saved_pos = std::mem::replace(&mut self.pos, 0);
        let parsed = self.rhs().and_then(|e| {
            if matches!(self.tok(), Tok::End) {
                Ok(e)
            } else {
                Err(self.err("f-string: expecting '}'"))
            }
        });
        self.toks = saved;
        self.pos = saved_pos;
        parsed
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::py::{dumps, Dump, J};
    use std::io::Write;
    use std::path::Path;
    use std::process::{Command, Stdio};

    fn constant(c: &C) -> String {
        match c {
            C::Str(s) => format!("s{}", dumps(&J::Str(s.clone()), Dump::DEFAULT)),
            C::Bytes => "b".into(),
            C::True => "True".into(),
            C::False => "False".into(),
            C::None => "None".into(),
            C::Ellipsis => "Ellipsis".into(),
            other if other.equals_one() => "num1".into(),
            _ => "num".into(),
        }
    }

    fn class_name(kind: &K) -> &'static str {
        match kind {
            K::Module { .. } => "Module",
            K::FunctionDef {
                is_async: false, ..
            } => "FunctionDef",
            K::FunctionDef { .. } => "AsyncFunctionDef",
            K::ClassDef { .. } => "ClassDef",
            K::Return(_) => "Return",
            K::Delete(_) => "Delete",
            K::Assign { .. } => "Assign",
            K::TypeAlias { .. } => "TypeAlias",
            K::AugAssign { .. } => "AugAssign",
            K::AnnAssign { .. } => "AnnAssign",
            K::For {
                is_async: false, ..
            } => "For",
            K::For { .. } => "AsyncFor",
            K::While { .. } => "While",
            K::If { .. } => "If",
            K::With {
                is_async: false, ..
            } => "With",
            K::With { .. } => "AsyncWith",
            K::Match { .. } => "Match",
            K::Raise { .. } => "Raise",
            K::Try { star: false, .. } => "Try",
            K::Try { .. } => "TryStar",
            K::Assert { .. } => "Assert",
            K::Import(_) => "Import",
            K::ImportFrom { .. } => "ImportFrom",
            K::Global(_) => "Global",
            K::Nonlocal(_) => "Nonlocal",
            K::Expr(_) => "Expr",
            K::Pass => "Pass",
            K::Break => "Break",
            K::Continue => "Continue",
            K::BoolOp { .. } => "BoolOp",
            K::NamedExpr { .. } => "NamedExpr",
            K::BinOp { .. } => "BinOp",
            K::UnaryOp { .. } => "UnaryOp",
            K::Lambda { .. } => "Lambda",
            K::IfExp { .. } => "IfExp",
            K::Dict { .. } => "Dict",
            K::Set(_) => "Set",
            K::ListComp { .. } => "ListComp",
            K::SetComp { .. } => "SetComp",
            K::DictComp { .. } => "DictComp",
            K::GeneratorExp { .. } => "GeneratorExp",
            K::Await(_) => "Await",
            K::Yield(_) => "Yield",
            K::YieldFrom(_) => "YieldFrom",
            K::Compare { .. } => "Compare",
            K::Call { .. } => "Call",
            K::FormattedValue { .. } => "FormattedValue",
            K::JoinedStr(_) => "JoinedStr",
            K::Constant(_) => "Constant",
            K::Attribute { .. } => "Attribute",
            K::Subscript { .. } => "Subscript",
            K::Starred { .. } => "Starred",
            K::Name { .. } => "Name",
            K::List { .. } => "List",
            K::Tuple { .. } => "Tuple",
            K::Slice { .. } => "Slice",
            K::Comprehension { .. } => "comprehension",
            K::ExceptHandler { .. } => "ExceptHandler",
            K::Arguments { .. } => "arguments",
            K::Arg { .. } => "arg",
            K::Keyword { .. } => "keyword",
            K::Alias { .. } => "alias",
            K::WithItem { .. } => "withitem",
            K::MatchCase { .. } => "match_case",
            K::MatchValue(_) => "MatchValue",
            K::MatchSingleton(_) => "MatchSingleton",
            K::MatchSequence(_) => "MatchSequence",
            K::MatchMapping { .. } => "MatchMapping",
            K::MatchClass { .. } => "MatchClass",
            K::MatchStar(_) => "MatchStar",
            K::MatchAs { .. } => "MatchAs",
            K::MatchOr(_) => "MatchOr",
            K::TypeVar { .. } => "TypeVar",
            K::ParamSpec(_) => "ParamSpec",
            K::TypeVarTuple(_) => "TypeVarTuple",
        }
    }

    fn item(t: &Tree, id: Id) -> String {
        let line = t.line(id);
        let opt = |o: &Option<String>| o.clone().unwrap_or_else(|| "None".into());
        match t.kind(id) {
            K::Name { id, ctx } => format!("Name {id} {ctx:?}@{line}"),
            K::Attribute { attr, ctx, .. } => format!("Attribute {attr} {ctx:?}"),
            K::Constant(c) => format!("Constant {}@{line}", constant(c)),
            K::BinOp { op, .. } => format!("BinOp {op:?}@{line}"),
            K::Compare { ops, .. } => format!(
                "Compare {}",
                ops.iter()
                    .map(|o| format!("{o:?}"))
                    .collect::<Vec<_>>()
                    .join(",")
            ),
            K::Alias { name, asname } => format!("alias {name} {}", opt(asname)),
            K::ImportFrom { module, level, .. } => format!("ImportFrom {} {level}", opt(module)),
            K::Keyword { arg, .. } => format!("keyword {}", opt(arg)),
            k @ (K::FunctionDef { name, .. } | K::ClassDef { name, .. }) => {
                format!("{} {name}", class_name(k))
            }
            K::Arg { name, .. } => format!("arg {name}"),
            K::ExceptHandler { name, .. } => format!("ExceptHandler {}", opt(name)),
            K::Global(names) => format!("Global {}", names.join(",")),
            K::Nonlocal(names) => format!("Nonlocal {}", names.join(",")),
            K::FormattedValue { conversion, .. } => format!("FormattedValue {conversion}"),
            K::MatchAs { name, .. } => format!("MatchAs {}", opt(name)),
            K::MatchStar(name) => format!("MatchStar {}", opt(name)),
            K::MatchMapping { rest, .. } => format!("MatchMapping {}", opt(rest)),
            K::MatchSingleton(c) => format!("MatchSingleton {}", constant(c)),
            K::MatchClass { kwd_attrs, .. } => format!("MatchClass {}", kwd_attrs.join(",")),
            K::TypeVar { name, .. } => format!("TypeVar {name}"),
            K::ParamSpec(name) => format!("ParamSpec {name}"),
            K::TypeVarTuple(name) => format!("TypeVarTuple {name}"),
            other => class_name(other).to_string(),
        }
    }

    /// Every node in `ast.walk` order, with what the planner reads of it.
    pub(crate) fn dump(tree: &Tree) -> Vec<String> {
        tree.walk(tree.root)
            .into_iter()
            .map(|id| item(tree, id))
            .collect()
    }

    /// A node's position as the dumps write it; nothing for a kind that has none.
    fn at(tree: &Tree, id: Id) -> String {
        tree.span(id).map_or_else(String::new, |s| {
            format!(" {}:{}-{}:{}", s.line, s.col, s.end_line, s.end_col)
        })
    }

    /// The comments of a text as the dumps write them.
    fn notes(text: &str) -> Vec<String> {
        match crate::pytok::comments(text) {
            Ok(found) => found
                .iter()
                .map(|c| {
                    format!(
                        "comment {} {}:{}-{}:{}",
                        dumps(&J::Str(c.text.clone()), Dump::DEFAULT),
                        c.start.0,
                        c.start.1,
                        c.end.0,
                        c.end.1
                    )
                })
                .collect(),
            Err(_) => vec!["comments: tokenize refuses the text".into()],
        }
    }

    /// The dump with every node's position, then the text's comments.
    fn full_dump(tree: &Tree, text: &str) -> Vec<String> {
        let mut out: Vec<String> = tree
            .walk(tree.root)
            .into_iter()
            .map(|id| item(tree, id) + &at(tree, id))
            .collect();
        out.extend(notes(text));
        out
    }

    /// The same full dump made by CPython; the singleton context and operator nodes, which no
    /// reader of the tree looks at, are left out, and so are empty literal pieces of an f-string.
    const DUMP: &str = r##"
import ast, io, json, sys, tokenize, warnings
warnings.simplefilter("ignore")
if sys.version_info[:2] != (3, 12):
    sys.exit("the planner's python is 3.12; this host runs " + sys.version)
SINGLETONS = (ast.expr_context, ast.operator, ast.boolop, ast.unaryop, ast.cmpop)
def constant(v):
    if isinstance(v, str): return "s" + json.dumps(v)
    if isinstance(v, bytes): return "b"
    if v is None or isinstance(v, bool) or v is Ellipsis: return repr(v)
    return "num1" if v == 1 else "num"
def item(n):
    t = type(n).__name__
    if isinstance(n, ast.Name): return f"Name {n.id} {type(n.ctx).__name__}@{n.lineno}"
    if isinstance(n, ast.Attribute): return f"Attribute {n.attr} {type(n.ctx).__name__}"
    if isinstance(n, ast.Constant): return f"Constant {constant(n.value)}@{n.lineno}"
    if isinstance(n, ast.BinOp): return f"BinOp {type(n.op).__name__}@{n.lineno}"
    if isinstance(n, ast.Compare): return "Compare " + ",".join(type(o).__name__ for o in n.ops)
    if isinstance(n, ast.alias): return f"alias {n.name} {n.asname}"
    if isinstance(n, ast.ImportFrom): return f"ImportFrom {n.module} {n.level}"
    if isinstance(n, ast.keyword): return f"keyword {n.arg}"
    if isinstance(n, (ast.FunctionDef, ast.AsyncFunctionDef, ast.ClassDef)): return f"{t} {n.name}"
    if isinstance(n, ast.arg): return f"arg {n.arg}"
    if isinstance(n, ast.ExceptHandler): return f"ExceptHandler {n.name}"
    if isinstance(n, (ast.Global, ast.Nonlocal)): return t + " " + ",".join(n.names)
    if isinstance(n, ast.FormattedValue): return f"FormattedValue {n.conversion}"
    if isinstance(n, (ast.MatchAs, ast.MatchStar)): return f"{t} {n.name}"
    if isinstance(n, ast.MatchMapping): return f"MatchMapping {n.rest}"
    if isinstance(n, ast.MatchSingleton): return f"MatchSingleton {constant(n.value)}"
    if isinstance(n, ast.MatchClass): return "MatchClass " + ",".join(n.kwd_attrs)
    if isinstance(n, (ast.TypeVar, ast.ParamSpec, ast.TypeVarTuple)): return f"{t} {n.name}"
    return t
def at(n):
    if not hasattr(n, "end_lineno"): return ""
    return f" {n.lineno}:{n.col_offset}-{n.end_lineno}:{n.end_col_offset}"
def notes(text):
    try:
        toks = list(tokenize.generate_tokens(io.StringIO(text).readline))
    except (tokenize.TokenError, SyntaxError):
        return ["comments: tokenize refuses the text"]
    return [f"comment {json.dumps(t.string)} {t.start[0]}:{t.start[1]}-{t.end[0]}:{t.end[1]}"
            for t in toks if t.type == tokenize.COMMENT]
def dump(text):
    try:
        tree = ast.parse(text)
    except (SyntaxError, ValueError):
        return None
    empty = {id(v) for n in ast.walk(tree) if isinstance(n, ast.JoinedStr)
             for v in n.values if isinstance(v, ast.Constant) and v.value == ""}
    nodes = [item(n) + at(n) for n in ast.walk(tree)
             if not isinstance(n, SINGLETONS) and id(n) not in empty]
    return nodes + notes(text)
json.dump([dump(t) for t in json.load(sys.stdin)], sys.stdout)
"##;

    /// Shapes the tracked files may not hold, each parsed by both.
    const SNIPPETS: &[&str] = &[
        "f\"{ x = }\"\nf\"a{x=}b\"\nf\"{x=!s}\"\nf\"{x=:>4}\"\nf\"{x:=5}\"\n",
        "f\"\"\"ab\ncd{x}\nef{y}gh\nij\"\"\"\n",
        "x = (f\"a{{b\"\n  \"c{d}\"\n  f\"e\")\n",
        "f\"{x:{y}}\" f\"{x:a{y}b}\"\nf\"{x!r:>{w}}\"\nf\"\" \"\"\nf\"{x:}\"\n",
        "f\"\"\"{\nx\n=}\"\"\"\nf\"{'a' + f'{\"b\"}'}\"\nf\"{\"q\"}\"\n",
        "rf\"\\{x}\\d\" + fr'{y}\\n'\n",
        "a = (b\n     / \"c\"\n     / \"d\")\ne = (f / \"g\") / \"h\"\n",
        "match p:\n    case [1, *rest] if rest:\n        pass\n    case {\"k\": v, **kw}:\n        pass\n    case Point(x=0, y=_) | None:\n        pass\n    case (a, b) as c:\n        pass\n    case -1 | 2+3j | \"s\" | m.CONST:\n        pass\n    case _:\n        pass\n",
        "match = 1\nmatch(x)\nmatch[0] = 2\n",
        "type Alias[T: int, *Ts, **P] = list[T]\ndef f[T](x: T) -> T: ...\nclass C[T](Base, metaclass=M): pass\n",
        "if (n := len(a)) > 10:\n    pass\n[y := 1, y ** 2]\nf(z := 3)\n",
        "async def g():\n    async with a as b, c:\n        pass\n    async for i in x:\n        await i\n    return [j async for j in y]\n",
        "try:\n    pass\nexcept* ValueError as e:\n    pass\nexcept* (A, B):\n    pass\nelse:\n    pass\nfinally:\n    pass\n",
        "with (a as b, c as d,):\n    pass\nwith (a, b) as c:\n    pass\nwith (a):\n    pass\n",
        "def f(a, b=1, /, c=2, *args, d, e=3, **kw): pass\nlambda: 0\nlambda x, *y, z=1, **w: x\n",
        "@dec\n@dec2(1)\nclass K:\n    x: int = 1\n    y: 'str'\n    def m(self): return self\n",
        "global a, b\ndel a, b[0], (c, d)\nx, *y = z\n[a, b] = c\na.b = c[1:2, ::3, 4] = d\nx += 1\nx **= 2\n",
        "a < b <= c != d is not e not in f in g is h\nnot a and b or c and not d\n-a ** -b\n~a @ b // c % d\n",
        "x = 1 if y else 2\nz = {**a, 'b': 1}\ns = {*a, b}\nd = {k: v for k, v in x if k if v}\ng = (i for i in y)\n",
        "def h():\n    yield\n    yield 1, 2\n    x = yield from y\n    return *a, b\n",
        "x = 0x1F + 0o17 + 0b101 + 1_000 + 1.5e-3 + 2j + .5 + 1. + 1e5\ny = 1 == 1.0\nb'by' b'tes'\n",
        "s = ('a' 'b'\n     'c')\nt = \"\"\"doc\nstring\"\"\"\nu = 'x\\\ny'\n",
        "import a.b.c as d, e\nfrom . import f\nfrom ..g.h import (i, j as k,)\nfrom ...l import *\n",
        "if a:\n    pass\nelif b:\n    pass\nelif c: pass\nelse:\n    pass\nwhile x:\n    break\nelse:\n    continue\n",
        "x = [\n    1,\n    2,\n]\ny = f(*a, **b, c=1)\nz = a[b][c](d).e\nprint(x, end='')\nassert x, 'm'\nraise E from c\n",
        "\u{feff}x = 1\n",
        "x = = 1\n",
        "def f(:\n",
        "'\\N{BULLET}'\n",
        "a = 1\r\nb = 2\rc = 3\n",
        "\u{e9} = '\u{e9}'  # \u{fc}\nf(x for x in y)\n(n := 1)\na[:]; a[::]; a[1:2, 3]\n",
        "f\"a{x=}\" \"b\" f\"{y:>{w}}\"\nf\"a{{b\" f\"{x!r:{y}.{z}}\" \"\"\n\"a\" \"b\" f\"{x}\" \"c\"\n",
        "x = 1  # c\r\n# top\n  # in\ny = (1, # z\n 2)\nz = f'''{\nx # f\n}'''\n#",
    ];

    fn first_difference(
        name: &str,
        got: &Option<Vec<String>>,
        want: &Option<Vec<String>>,
    ) -> String {
        match (got, want) {
            (Some(g), Some(w)) => {
                let i = g
                    .iter()
                    .zip(w)
                    .position(|(a, b)| a != b)
                    .unwrap_or(g.len().min(w.len()));
                format!(
                    "{name}: node {i}: here {:?}, CPython {:?}",
                    g.get(i),
                    w.get(i)
                )
            }
            (g, w) => format!(
                "{name}: parses here {}, in CPython {}",
                g.is_some(),
                w.is_some()
            ),
        }
    }

    #[test]
    fn pyparse_matches_cpython_on_the_tracked_python() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../..");
        let listed = Command::new("git")
            .arg("-C")
            .arg(&root)
            .args(["ls-files", "-z", "--", "*.py"])
            .output()
            .expect("git ls-files");
        let paths: Vec<String> = String::from_utf8_lossy(&listed.stdout)
            .split('\0')
            .filter(|p| !p.is_empty())
            .map(String::from)
            .collect();
        assert!(
            paths.len() > 100,
            "the repository lists {} python files",
            paths.len()
        );
        let mut texts: Vec<(String, String)> = paths
            .iter()
            .map(|p| {
                (
                    p.clone(),
                    String::from_utf8_lossy(&std::fs::read(root.join(p)).expect("a tracked file"))
                        .into_owned(),
                )
            })
            .collect();
        texts.extend(
            SNIPPETS
                .iter()
                .enumerate()
                .map(|(i, s)| (format!("snippet {i}"), s.to_string())),
        );
        let input =
            serde_json::to_string(&texts.iter().map(|(_, t)| t).collect::<Vec<_>>()).expect("json");
        let mut child = Command::new("python3")
            .args(["-I", "-c", DUMP])
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .expect("python3");
        // A python that refuses the dump ends before it reads, so the write's failure is judged
        // after what the python said of it.
        let fed = child
            .stdin
            .take()
            .expect("stdin")
            .write_all(input.as_bytes());
        let out = child.wait_with_output().expect("python3");
        assert!(
            out.status.success(),
            "python3: {}",
            String::from_utf8_lossy(&out.stderr)
        );
        fed.expect("write");
        let expected: Vec<Option<Vec<String>>> =
            serde_json::from_slice(&out.stdout).expect("the dump");
        assert_eq!(expected.len(), texts.len());
        let bad: Vec<String> = texts
            .iter()
            .zip(&expected)
            .filter_map(|((name, text), want)| {
                let got = parse(text).ok().map(|t| full_dump(&t, text));
                (got != *want).then(|| first_difference(name, &got, want))
            })
            .collect();
        assert!(
            bad.is_empty(),
            "{} of {} texts differ:\n{}",
            bad.len(),
            texts.len(),
            bad.join("\n")
        );
    }

    #[test]
    fn pyparse_positions_and_refusals() {
        let tree = parse("a = (b\n     / \"c\") / \"d\"\n").unwrap();
        let lines: Vec<String> = dump(&tree)
            .into_iter()
            .filter(|s| s.starts_with("BinOp") || s.starts_with("Constant"))
            .collect();
        assert_eq!(
            lines,
            [
                "BinOp Div@1",
                "BinOp Div@1",
                "Constant s\"d\"@2",
                "Constant s\"c\"@2"
            ]
        );
        assert!(parse("x = = 1\n").is_err());
        assert!(parse("def f(:\n").is_err());
        assert!(parse("x = 1\0").is_err());
        let tree = parse("'doc'\nf'a{b}c'\n").unwrap();
        assert_eq!(
            dump(&tree)[4..],
            [
                "JoinedStr",
                "Constant s\"a\"@2",
                "FormattedValue -1",
                "Constant s\"c\"@2",
                "Name b Load@2"
            ]
        );
    }

    #[test]
    fn pyparse_a_node_spans_what_its_rule_consumed() {
        let text = "f(x for x in y)\n(n := 1)\nif a:\n  pass\nelif b:\n  x = '\u{e9}'\nf\"a{x=}\" \"b\" f\"{y:>{w}}\"\n";
        let tree = parse(text).unwrap();
        let got: Vec<String> = tree
            .walk(tree.root)
            .into_iter()
            .map(|id| format!("{}{}", class_name(tree.kind(id)), at(&tree, id)))
            .collect();
        for want in [
            "Module",
            "comprehension",
            "Call 1:0-1:15",
            "GeneratorExp 1:1-1:15",
            "NamedExpr 2:1-2:7",
            "Name 2:1-2:2",
            "If 3:0-6:10",
            "If 5:0-6:10",
            "Assign 6:2-6:10",
            "Constant 6:6-6:10",
            "JoinedStr 7:0-7:24",
            "Constant 7:2-7:6",
            "FormattedValue 7:3-7:7",
            "JoinedStr 7:17-7:22",
            "FormattedValue 7:19-7:22",
        ] {
            assert!(got.iter().any(|g| g == want), "{want} is not in {got:?}");
        }
    }
}

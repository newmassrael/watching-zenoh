// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! What a file holds at its top level as data, and what reads it, read by the grammar (`syn`):
//! each `const` and `static` item with the strings its value holds, and each unit of code (a
//! `fn`, a method, an associated `const`) with the names it reads and the calls it makes.
//!
//! A gate that judges a module's tables asks three questions of them: which strings a table
//! holds, whether it becomes a pattern, and which code reads it. This reader answers what the
//! grammar says and decides nothing: the gate names the calls that build a pattern and the code
//! that is only a test's.
//!
//! The file is parsed apart from [`crate::Syntax`], which keeps no tree: only the gates that
//! judge tables ask for this view, and each asks once per file ([`crate::SourceFile::tables`]).
//!
//! A name is read as it is written. A one-segment path is its identifier; `Self::x`, and a
//! method called on `self`, are `Type::x` of the `impl` they are in; a path that starts at
//! `super`, `self` or `crate` loses those segments; any other path is its last two segments
//! (`Re::new`, `pyre::Re::new` alike). A format string's captured names (`{NAME}`,
//! `{NAME:>4}`) are read too.

use std::collections::BTreeSet;

use proc_macro2::{TokenStream, TokenTree};
use syn::parse::Parser;
use syn::punctuated::Punctuated;
use syn::visit::{self, Visit};
use syn::{
    Attribute, BinOp, Expr, ExprLit, FnArg, ImplItem, Item, Lit, Macro, Pat, Path, Signature,
    Token, Type,
};

use crate::cfg;

/// A `const` or `static` item at a file's top level.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Table {
    pub name: String,
    /// The last segment of its declared type when that type is a path (`Cli`, `LazyLock`);
    /// none for a reference, an array, a tuple.
    pub type_name: Option<String>,
    /// Whether the item exists only in a test build.
    pub test_only: bool,
    /// What its value holds and reads.
    pub code: Code,
}

/// A unit of code: a `fn` with a body, a method, or an associated `const`, wherever in the file
/// it is. Its key is its name, the `impl`'s type before it for a method (`Type::name`), and the
/// inline modules it is in before that (`tests::helper`).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Unit {
    pub key: String,
    /// Whether the unit exists only in a test build: it, or something it is inside, is under a
    /// `cfg` that requires one.
    pub test_only: bool,
    /// Each parameter's name when it binds one identifier; a receiver is not a parameter.
    pub params: Vec<Option<String>>,
    pub code: Code,
}

/// What a stretch of code holds and reads.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Code {
    /// Every string literal, in the order of the text; a `concat!` of literals is one string.
    pub strings: Vec<String>,
    /// The string literals that are elements of an array, a tuple or a `vec!`, or the value of
    /// a field of a struct expression: a struct row is a tuple whose members are named.
    pub members: Vec<String>,
    /// Every name read.
    pub reads: BTreeSet<String>,
    /// The names read inside an expression that builds a string: `format!`, `+`, a `join` or
    /// a `concat` call.
    pub composed: BTreeSet<String>,
    /// Every call, a method's included, in the order of the text.
    pub calls: Vec<Call>,
    /// A loop's or a closure's variable, with the names read by what it iterates: a `for`
    /// over an expression, or a closure handed to a method of one.
    pub binds: Vec<(String, BTreeSet<String>)>,
}

/// A call, its callee named as a read is; a method called on anything but `self` is `.name`.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Call {
    pub callee: String,
    /// Its arguments; a method's receiver is not one.
    pub args: Vec<Arg>,
}

/// One argument of a call.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Arg {
    /// The name the argument is, behind any `&`, `*` or parentheses.
    pub name: Option<String>,
    pub reads: BTreeSet<String>,
    pub composed: BTreeSet<String>,
}

/// What a file holds at its top level as data, and what reads it.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Tables {
    /// The top-level `const` and `static` items, in the order of the text. One inside an
    /// inline module is a unit, not a table.
    pub tables: Vec<Table>,
    pub units: Vec<Unit>,
}

impl Tables {
    /// `text` read as a file of items; the error names the line the grammar stopped at.
    pub fn parse(text: &str) -> Result<Tables, String> {
        let read = syn::parse_file(text)
            .map(|file| {
                let mut tables = Tables::default();
                let test_file = cfg::requires_test(&file.attrs);
                for item in &file.items {
                    tables.item(item, "", test_file, true);
                }
                tables
            })
            .map_err(|e| format!("line {}: {e}", e.span().start().line));
        // Every location is read by now, an error's line included; the thread's map from spans
        // to the text is let go of, as `Syntax::parse` lets it go.
        proc_macro2::extra::invalidate_current_thread_spans();
        read
    }

    fn item(&mut self, item: &Item, prefix: &str, in_test: bool, top: bool) {
        match item {
            Item::Const(c) => {
                let test_only = in_test || cfg::requires_test(&c.attrs);
                self.datum(&c.ident.to_string(), &c.ty, &c.expr, prefix, test_only, top);
            }
            Item::Static(s) => {
                let test_only = in_test || cfg::requires_test(&s.attrs);
                self.datum(&s.ident.to_string(), &s.ty, &s.expr, prefix, test_only, top);
            }
            Item::Fn(f) => {
                let test_only = in_test || cfg::requires_test(&f.attrs);
                let mut reader = Reader::new(None);
                reader.visit_block(&f.block);
                self.units.push(Unit {
                    key: format!("{prefix}{}", f.sig.ident),
                    test_only,
                    params: params(&f.sig),
                    code: reader.code,
                });
            }
            Item::Impl(imp) => {
                let in_test = in_test || cfg::requires_test(&imp.attrs);
                let ty = last_segment(&imp.self_ty).unwrap_or_default();
                for member in &imp.items {
                    let mut reader = Reader::new(Some(ty.clone()));
                    let (name, attrs, params) = match member {
                        ImplItem::Fn(f) => {
                            reader.visit_block(&f.block);
                            (&f.sig.ident, &f.attrs, params(&f.sig))
                        }
                        ImplItem::Const(c) => {
                            reader.visit_expr(&c.expr);
                            (&c.ident, &c.attrs, Vec::new())
                        }
                        _ => continue,
                    };
                    self.units.push(Unit {
                        key: format!("{prefix}{ty}::{name}"),
                        test_only: in_test || cfg::requires_test(attrs),
                        params,
                        code: reader.code,
                    });
                }
            }
            Item::Mod(m) => {
                let Some((_, items)) = &m.content else {
                    return;
                };
                let in_test = in_test || cfg::requires_test(&m.attrs);
                let prefix = format!("{prefix}{}::", m.ident);
                for inner in items {
                    self.item(inner, &prefix, in_test, false);
                }
            }
            _ => {}
        }
    }

    fn datum(
        &mut self,
        name: &str,
        ty: &Type,
        expr: &Expr,
        prefix: &str,
        test_only: bool,
        top: bool,
    ) {
        let mut reader = Reader::new(None);
        reader.visit_expr(expr);
        if top {
            self.tables.push(Table {
                name: name.to_string(),
                type_name: last_segment(ty),
                test_only,
                code: reader.code,
            });
        } else {
            self.units.push(Unit {
                key: format!("{prefix}{name}"),
                test_only,
                params: Vec::new(),
                code: reader.code,
            });
        }
    }
}

/// The parameters of `sig`, each by the one identifier it binds.
fn params(sig: &Signature) -> Vec<Option<String>> {
    sig.inputs
        .iter()
        .filter_map(|input| match input {
            FnArg::Receiver(_) => None,
            FnArg::Typed(typed) => Some(pat_ident(&typed.pat)),
        })
        .collect()
}

/// The one identifier a pattern binds, behind `&` and a type ascription.
fn pat_ident(pat: &Pat) -> Option<String> {
    match pat {
        Pat::Ident(ident) if ident.subpat.is_none() => Some(ident.ident.to_string()),
        Pat::Reference(reference) => pat_ident(&reference.pat),
        Pat::Type(typed) => pat_ident(&typed.pat),
        Pat::Paren(paren) => pat_ident(&paren.pat),
        _ => None,
    }
}

/// The last segment of a type that is a path.
fn last_segment(ty: &Type) -> Option<String> {
    match ty {
        Type::Path(path) => path.path.segments.last().map(|s| s.ident.to_string()),
        Type::Group(group) => last_segment(&group.elem),
        Type::Paren(paren) => last_segment(&paren.elem),
        _ => None,
    }
}

/// The name an expression is, behind `&`, `*`, parentheses and a group.
fn direct_name(expr: &Expr, ty: Option<&str>) -> Option<String> {
    match expr {
        Expr::Path(path) if path.qself.is_none() => path_name(&path.path, ty),
        Expr::Reference(reference) => direct_name(&reference.expr, ty),
        Expr::Unary(unary) if matches!(unary.op, syn::UnOp::Deref(_)) => {
            direct_name(&unary.expr, ty)
        }
        Expr::Paren(paren) => direct_name(&paren.expr, ty),
        Expr::Group(group) => direct_name(&group.expr, ty),
        _ => None,
    }
}

/// A path as a read names it (the module docs).
fn path_name(path: &Path, ty: Option<&str>) -> Option<String> {
    let segments: Vec<String> = path.segments.iter().map(|s| s.ident.to_string()).collect();
    if let (Some(ty), [first, rest]) = (ty, segments.as_slice()) {
        if first == "Self" {
            return Some(format!("{ty}::{rest}"));
        }
    }
    let start = segments
        .iter()
        .take_while(|s| matches!(s.as_str(), "super" | "self" | "crate"))
        .count();
    match &segments[start..] {
        [] => None,
        [one] => Some(one.clone()),
        [.., a, b] => Some(format!("{a}::{b}")),
    }
}

/// The names a format string captures: `{NAME}` and `{NAME:spec}`, not `{{`, a position or
/// an empty pair.
fn captures(format: &str) -> Vec<String> {
    let mut names = Vec::new();
    let mut chars = format.char_indices().peekable();
    while let Some((at, c)) = chars.next() {
        if c == '}' {
            if chars.peek().map(|&(_, n)| n) == Some('}') {
                chars.next();
            }
            continue;
        }
        if c != '{' {
            continue;
        }
        if chars.peek().map(|&(_, n)| n) == Some('{') {
            chars.next();
            continue;
        }
        let rest = &format[at + 1..];
        let end = rest.find(['}', ':']).unwrap_or(rest.len());
        let name = rest[..end].trim();
        let mut letters = name.chars();
        if letters
            .next()
            .is_some_and(|f| f.is_alphabetic() || f == '_')
            && letters.all(|l| l.is_alphanumeric() || l == '_')
        {
            names.push(name.to_string());
        }
    }
    names
}

/// The macros whose first string argument (after a writer, for `write!`) is a format string.
const FORMAT_MACROS: [&str; 10] = [
    "format",
    "format_args",
    "print",
    "println",
    "eprint",
    "eprintln",
    "write",
    "writeln",
    "panic",
    "unreachable",
];

/// The macros whose arguments are composed into one string.
const COMPOSING_MACROS: [&str; 3] = ["format", "format_args", "concat"];

/// The methods that build one string from their receiver and arguments.
const COMPOSING_METHODS: [&str; 2] = ["join", "concat"];

struct Reader {
    /// The type of the `impl` the code is in.
    ty: Option<String>,
    code: Code,
}

impl Reader {
    fn new(ty: Option<String>) -> Reader {
        Reader {
            ty,
            code: Code::default(),
        }
    }

    /// What `expr` reads and composes, read apart.
    fn apart(&self, expr: &Expr) -> Code {
        let mut reader = Reader::new(self.ty.clone());
        reader.visit_expr(expr);
        reader.code
    }

    fn arg(&self, expr: &Expr) -> Arg {
        let code = self.apart(expr);
        Arg {
            name: direct_name(expr, self.ty.as_deref()),
            reads: code.reads,
            composed: code.composed,
        }
    }

    fn member(&mut self, expr: &Expr) {
        if let Expr::Lit(ExprLit {
            lit: Lit::Str(s), ..
        }) = expr
        {
            self.code.members.push(s.value());
        }
    }

    /// A macro's arguments, read as the expressions they are when they are expressions.
    fn read_macro(&mut self, mac: &Macro) {
        let name = mac
            .path
            .segments
            .last()
            .map(|s| s.ident.to_string())
            .unwrap_or_default();
        let parsed = Punctuated::<Expr, Token![,]>::parse_terminated.parse2(mac.tokens.clone());
        let Ok(args) = parsed else {
            if name == "vec" {
                if let Ok(repeat) = syn::parse2::<ExprRepeatLike>(mac.tokens.clone()) {
                    self.member(&repeat.0);
                    self.visit_expr(&repeat.0);
                    self.visit_expr(&repeat.1);
                    return;
                }
            }
            self.read_tokens(mac.tokens.clone());
            return;
        };
        let literal = |e: &Expr| match e {
            Expr::Lit(ExprLit { lit, .. }) => match lit {
                Lit::Str(s) => Some(s.value()),
                Lit::Char(c) => Some(c.value().to_string()),
                Lit::Int(i) => Some(i.base10_digits().to_string()),
                Lit::Float(f) => Some(f.base10_digits().to_string()),
                Lit::Bool(b) => Some(b.value.to_string()),
                _ => None,
            },
            _ => None,
        };
        if name == "concat" {
            let joined: Option<Vec<String>> = args.iter().map(literal).collect();
            if let Some(parts) = joined {
                self.code.strings.push(parts.concat());
                return;
            }
        }
        let mut code = Code::default();
        std::mem::swap(&mut code, &mut self.code);
        for arg in &args {
            if name == "vec" {
                self.member(arg);
            }
            self.visit_expr(arg);
        }
        if FORMAT_MACROS.contains(&name.as_str()) {
            let skip = usize::from(name == "write" || name == "writeln");
            if let Some(Expr::Lit(ExprLit {
                lit: Lit::Str(s), ..
            })) = args.iter().nth(skip)
            {
                self.code.reads.extend(captures(&s.value()));
            }
        }
        if COMPOSING_MACROS.contains(&name.as_str()) {
            self.code.composed.extend(self.code.reads.iter().cloned());
        }
        std::mem::swap(&mut code, &mut self.code);
        merge(&mut self.code, code);
    }

    /// Tokens no expression grammar reads: their string literals and their identifiers.
    fn read_tokens(&mut self, tokens: TokenStream) {
        for tree in tokens {
            match tree {
                TokenTree::Group(group) => self.read_tokens(group.stream()),
                TokenTree::Ident(ident) => {
                    self.code.reads.insert(ident.to_string());
                }
                TokenTree::Literal(literal) => {
                    if let Ok(Lit::Str(s)) = syn::parse2::<Lit>(TokenTree::Literal(literal).into())
                    {
                        self.code.strings.push(s.value());
                    }
                }
                TokenTree::Punct(_) => {}
            }
        }
    }
}

/// `vec![x; n]`.
struct ExprRepeatLike(Expr, Expr);

impl syn::parse::Parse for ExprRepeatLike {
    fn parse(input: syn::parse::ParseStream) -> syn::Result<Self> {
        let value: Expr = input.parse()?;
        input.parse::<Token![;]>()?;
        let count: Expr = input.parse()?;
        Ok(ExprRepeatLike(value, count))
    }
}

fn merge(into: &mut Code, from: Code) {
    into.strings.extend(from.strings);
    into.members.extend(from.members);
    into.reads.extend(from.reads);
    into.composed.extend(from.composed);
    into.calls.extend(from.calls);
    into.binds.extend(from.binds);
}

impl<'ast> Visit<'ast> for Reader {
    // An attribute is no part of the value: a doc comment is prose about the code.
    fn visit_attribute(&mut self, _attr: &'ast Attribute) {}

    fn visit_expr_lit(&mut self, lit: &'ast ExprLit) {
        if let Lit::Str(s) = &lit.lit {
            self.code.strings.push(s.value());
        }
    }

    fn visit_expr_path(&mut self, path: &'ast syn::ExprPath) {
        if path.qself.is_none() {
            if let Some(name) = path_name(&path.path, self.ty.as_deref()) {
                self.code.reads.insert(name);
            }
        }
        visit::visit_expr_path(self, path);
    }

    fn visit_expr_array(&mut self, array: &'ast syn::ExprArray) {
        for elem in &array.elems {
            self.member(elem);
        }
        visit::visit_expr_array(self, array);
    }

    fn visit_expr_tuple(&mut self, tuple: &'ast syn::ExprTuple) {
        for elem in &tuple.elems {
            self.member(elem);
        }
        visit::visit_expr_tuple(self, tuple);
    }

    fn visit_expr_struct(&mut self, row: &'ast syn::ExprStruct) {
        for field in &row.fields {
            self.member(&field.expr);
        }
        visit::visit_expr_struct(self, row);
    }

    fn visit_expr_binary(&mut self, binary: &'ast syn::ExprBinary) {
        if matches!(binary.op, BinOp::Add(_)) {
            let left = self.apart(&binary.left);
            let right = self.apart(&binary.right);
            self.code.composed.extend(left.reads);
            self.code.composed.extend(right.reads);
        }
        visit::visit_expr_binary(self, binary);
    }

    fn visit_expr_call(&mut self, call: &'ast syn::ExprCall) {
        if let Some(callee) = direct_name(&call.func, self.ty.as_deref()) {
            let args = call.args.iter().map(|a| self.arg(a)).collect();
            self.code.calls.push(Call { callee, args });
        }
        visit::visit_expr_call(self, call);
    }

    fn visit_expr_method_call(&mut self, call: &'ast syn::ExprMethodCall) {
        let method = call.method.to_string();
        let on_self = matches!(&*call.receiver, Expr::Path(p) if p.path.is_ident("self"));
        // A method of some other value is told apart from a function of this file by its dot.
        let callee = match (&self.ty, on_self) {
            (Some(ty), true) => format!("{ty}::{method}"),
            _ => format!(".{method}"),
        };
        if on_self {
            self.code.reads.insert(callee.clone());
        }
        let args = call.args.iter().map(|a| self.arg(a)).collect();
        self.code.calls.push(Call { callee, args });
        let receiver = self.apart(&call.receiver);
        if COMPOSING_METHODS.contains(&method.as_str()) {
            self.code.composed.extend(receiver.reads.iter().cloned());
            for arg in &call.args {
                self.code.composed.extend(self.apart(arg).reads);
            }
        }
        for arg in &call.args {
            if let Expr::Closure(closure) = arg {
                for input in &closure.inputs {
                    if let Some(name) = pat_ident(input) {
                        self.code.binds.push((name, receiver.reads.clone()));
                    }
                }
            }
        }
        visit::visit_expr_method_call(self, call);
    }

    fn visit_expr_for_loop(&mut self, the_loop: &'ast syn::ExprForLoop) {
        if let Some(name) = pat_ident(&the_loop.pat) {
            let iterable = self.apart(&the_loop.expr);
            self.code.binds.push((name, iterable.reads));
        }
        visit::visit_expr_for_loop(self, the_loop);
    }

    fn visit_macro(&mut self, mac: &'ast Macro) {
        self.read_macro(mac);
    }
}

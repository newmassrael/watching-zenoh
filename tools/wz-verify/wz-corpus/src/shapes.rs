// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! What each type and static of a file holds, read by the grammar (`syn`): every field of a
//! struct, of an enum's variant and of a union, every `static`, and every `type` alias, each
//! with the shape of the type it names; and what a reader of names needs of the file besides
//! ([`crate::type_graph`]): each type it defines with its generic parameters, each name its `use`
//! and `extern crate` items bring in, each inline module, and each `impl Copy`.
//!
//! A gate that asks where a layer keeps rows of a table reads the shape, not the text: a field's
//! type written over several lines, nested generics and a path through `core::` or `alloc::`
//! read as one tree. The file is parsed apart from [`crate::Syntax`], which keeps no types: only
//! the gates that judge what a type holds ask for this view, once per file
//! ([`crate::SourceFile::shapes`]).
//!
//! What the reader does not see: a field a `macro_rules!` template declares (its body is no
//! item until it is expanded), and a field a build script or a proc macro writes. A macro whose
//! body reads as items (`thread_local!`) is read.

use std::str::FromStr;

use proc_macro2::TokenStream;
use serde::{Deserialize, Serialize};
use syn::ext::IdentExt;
use syn::parse::Parser;
use syn::visit::{self, Visit};
use syn::{Attribute, Fields, GenericArgument, PathArguments, ReturnType, Type};

use crate::cfg;

/// The shape of a type, as written.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Shape {
    /// A path (`Vec<Row>`, `core::cell::Cell<u8>`, `T`): each segment with the types its
    /// generic arguments name. A lifetime and a const argument are left out.
    Path(Vec<Segment>),
    /// `[elem; len]`.
    Array(Box<Shape>),
    /// `[elem]`.
    Slice(Box<Shape>),
    /// `&elem` (shared) or `&mut elem`.
    Ref {
        mutable: bool,
        elem: Box<Shape>,
    },
    /// `*const elem` or `*mut elem`.
    Ptr(Box<Shape>),
    Tuple(Vec<Shape>),
    /// A function pointer: what it takes and gives is no storage of the value that holds it.
    FnPtr,
    /// `dyn Trait`, `impl Trait`, `!`, `_`, a macro in type position.
    Opaque,
}

/// The first segment of a qualified path `<Q as Trait>::Name`: its one argument is `Q`, and the
/// segments after it are the associated types read of `Q` (`Name`), the trait's left out.
pub const QUALIFIED: &str = "<qualified>";

/// One segment of a path type.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Segment {
    pub ident: String,
    /// The types among its generic arguments, in their order (an associated type's binding
    /// `Item = T` gives `T`).
    pub args: Vec<Shape>,
    /// Of the first segment of a qualified path (`<Q as Trait>::Name`): the trait, by the last
    /// segment of its path; none where the path names no trait (`<Q>::Name`) and on every other
    /// segment.
    pub as_trait: Option<String>,
}

impl Shape {
    /// The last segment of a path type.
    pub fn last(&self) -> Option<&Segment> {
        match self {
            Shape::Path(segments) => segments.last(),
            _ => None,
        }
    }
}

/// What kind of item a site is a part of.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum SiteKind {
    /// A field of a struct.
    Struct,
    /// A field of an enum's variant.
    Variant,
    /// A field of a union.
    Union,
    /// A `static` item.
    Static,
}

/// A `cfg` predicate as far as a build's features decide it: `feature = ".."`, `test` (never a
/// shipped build), and `all`, `any`, `not` of those; every other predicate (a target's, or a name a
/// tool sets) is left to the build.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Cfg {
    Feature(String),
    Test,
    /// A bare name that is no `test` (`miri`, `unix`).
    Named(String),
    Other,
    Not(Box<Cfg>),
    All(Vec<Cfg>),
    Any(Vec<Cfg>),
}

impl Cfg {
    /// Whether it holds in a build of a crate with `features` on: none where the build's target
    /// decides.
    pub fn holds(&self, features: &std::collections::BTreeSet<String>) -> Option<bool> {
        match self {
            Cfg::Feature(name) => Some(features.contains(name)),
            Cfg::Test => Some(false),
            Cfg::Named(_) | Cfg::Other => None,
            Cfg::Not(inner) => inner.holds(features).map(|held| !held),
            Cfg::All(args) => {
                let held: Vec<Option<bool>> = args.iter().map(|a| a.holds(features)).collect();
                if held.contains(&Some(false)) {
                    Some(false)
                } else if held.iter().all(|h| *h == Some(true)) {
                    Some(true)
                } else {
                    None
                }
            }
            Cfg::Any(args) => {
                let held: Vec<Option<bool>> = args.iter().map(|a| a.holds(features)).collect();
                if held.contains(&Some(true)) {
                    Some(true)
                } else if held.iter().all(|h| *h == Some(false)) {
                    Some(false)
                } else {
                    None
                }
            }
        }
    }
}

/// A place a value of a type is kept: a field, or a static.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Site {
    pub kind: SiteKind,
    /// The inline modules it is inside, outermost first, by their names.
    pub inline: Vec<String>,
    /// Whether it is inside the body of a function, where no path from its module names it.
    pub in_fn: bool,
    /// The type the field belongs to (`Engine`, `Engine::Running` for a variant's field); the
    /// static's own name.
    pub item: String,
    /// The field's name, or its position in a tuple; empty for a static.
    pub field: String,
    /// The offset of the field's (or the static's) first token.
    pub at: usize,
    pub shape: Shape,
    /// The predicates of its own `#[cfg(..)]` attributes.
    pub cfg: Vec<Cfg>,
}

/// A `type` alias outside an `impl` or a trait.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Alias {
    pub name: String,
    pub shape: Shape,
}

/// What kind of type a file defines.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum DefKind {
    Struct,
    Enum,
    Union,
    Trait,
    /// A `type` alias outside an `impl` or a trait.
    Alias,
}

/// Whether a generic parameter takes a type or a value.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum ParamKind {
    Type,
    Const,
}

/// A generic parameter of a type, lifetimes left out: a written argument names no storage of
/// a lifetime.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Param {
    pub name: String,
    pub kind: ParamKind,
    /// The type it stands for where an argument leaves it out (`R = ()`).
    pub default: Option<Shape>,
    /// The traits it is bounded by, where it is declared or in the `where` clause, each by the
    /// last segment of its path: those whose associated types a path through it reads.
    pub bounds: Vec<String>,
}

/// A type a file defines.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct TypeDef {
    pub kind: DefKind,
    pub name: String,
    /// The inline modules it is inside, outermost first.
    pub inline: Vec<String>,
    /// Whether it is defined inside the body of a function.
    pub in_fn: bool,
    pub params: Vec<Param>,
    /// The offset of its name.
    pub at: usize,
    /// The offset of the item's first token, its outer attributes' and doc comments' included.
    pub item_start: usize,
    /// The offset just past the item's last token.
    pub end: usize,
    /// Whether some build that is not a test build derives `Copy` for it.
    pub derives_copy: bool,
    /// Whether some build that is not a test build derives `Clone` for it.
    pub derives_clone: bool,
    /// The predicates of its own `#[cfg(..)]` attributes.
    pub cfg: Vec<Cfg>,
    /// Whether it is `#[repr(transparent)]`: its one field under another name.
    pub transparent: bool,
    /// What an alias stands for.
    pub alias: Option<Shape>,
    /// Of a trait: its supertraits, each by the last segment of its path.
    pub supertraits: Vec<String>,
}

/// A type an impl of a trait gives an associated type of the trait:
/// `impl<..> Trait for Self { type Name<..> = shape; }`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct AssocType {
    /// The inline modules it is inside, outermost first.
    pub inline: Vec<String>,
    /// Whether the impl is inside the body of a function.
    pub in_fn: bool,
    /// The trait, by the last segment of its path.
    pub trait_name: String,
    /// The type the impl is for.
    pub self_shape: Shape,
    /// The impl's own generic parameters.
    pub impl_params: Vec<Param>,
    pub name: String,
    /// The associated type's own generic parameters.
    pub params: Vec<Param>,
    pub shape: Shape,
    /// The offset of its name.
    pub at: usize,
}

/// One name a `use` (or an `extern crate`) brings into its module, or one glob.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct UseDecl {
    /// The inline modules it is inside, outermost first.
    pub inline: Vec<String>,
    /// Whether it is inside the body of a function, whose scope alone it serves.
    pub in_fn: bool,
    /// The path as written, each segment unraw; `::` first for a path from the extern prelude
    /// (`use ::x`, `extern crate x`).
    pub path: Vec<String>,
    /// The name it binds (the last segment, or its `as` name); None for a glob, whose path is
    /// the module it opens.
    pub bind: Option<String>,
}

/// An inline module, `mod name { .. }`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct InlineMod {
    /// The inline modules it is inside, outermost first.
    pub inline: Vec<String>,
    pub name: String,
}

/// An `impl Copy for <Type>` (or, among [`Shapes::clone_impls`], an `impl Clone`) of the file:
/// the type's last segment, in the inline modules the `impl` is inside.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct CopyImpl {
    pub inline: Vec<String>,
    pub name: String,
}

/// A value as the text writes it: what a constant, a static or a discriminant holds.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub enum Value {
    /// An integer literal, a leading minus and a cast read through (`-1`, `0x10 as u8`).
    Int(i128),
    Str(String),
    Bool(bool),
    Char(char),
    /// The bytes of a byte string or a byte literal.
    Bytes(Vec<u8>),
    /// An array or a tuple, or a reference to one, each element read as a value.
    List(Vec<Value>),
    /// Anything else, by its text with each run of whitespace one space: an expression is not
    /// evaluated, so two of these are one value only when they are written alike.
    Expr(String),
}

/// What an item is declared in, past its inline modules.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Container {
    /// A module, or a function's body.
    Module,
    /// An `impl` block: its self type, and the trait it implements when it implements one.
    Impl {
        self_ty: Shape,
        implements: Option<Shape>,
    },
    /// A trait's own body, by the trait's name.
    Trait(String),
}

/// One variant of an enum, outside a test build.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Variant {
    /// The inline modules it is inside, outermost first.
    pub inline: Vec<String>,
    /// The enum's name.
    pub item: String,
    pub name: String,
    /// How many fields it has: 0 for a unit variant.
    pub fields: usize,
    /// The discriminant it states, where it states one.
    pub discriminant: Option<Value>,
    /// Whether the enum is inside the body of a function.
    pub in_fn: bool,
    /// The offset of its name, and the offset just past its last token.
    pub at: usize,
    pub end: usize,
}

/// A `const` or a `static`, at any depth, outside a test build.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Constant {
    /// The inline modules it is inside, outermost first.
    pub inline: Vec<String>,
    pub container: Container,
    pub name: String,
    pub is_static: bool,
    pub shape: Shape,
    /// What it holds; a trait's constant with no default holds `Expr("")`.
    pub value: Value,
    /// Whether it is inside the body of a function.
    pub in_fn: bool,
    /// The offset of its name, and the offset just past its last token.
    pub at: usize,
    pub end: usize,
}

/// What a body reads, as far as a value is followed from where it is read to a call: a name
/// (a parameter, a local) or a field of `self`.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub enum Read {
    Name(String),
    SelfField(String),
}

/// Where a body passes what it reads: each binding (the names a pattern binds and what the
/// value bound is read from: `let`, `for`, `if let`, `while let`, a `match` arm) and each
/// call (the function's or the method's last name, and what its arguments and its receiver are
/// read from). The items the body declares are left out.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Flow {
    pub binds: Vec<(Vec<String>, Vec<Read>)>,
    pub calls: Vec<(String, Vec<Read>)>,
}

impl Flow {
    /// What `source` names among the reads that reach a call `calls` takes: each read is a
    /// source itself, or a name bound from reads, followed through the bindings to a fixpoint.
    pub fn reaching<S: Ord + Clone>(
        &self,
        source: impl Fn(&Read) -> Option<S>,
        calls: impl Fn(&str) -> bool,
    ) -> std::collections::BTreeSet<S> {
        use std::collections::{BTreeMap, BTreeSet};
        let mut names: BTreeMap<&str, BTreeSet<S>> = BTreeMap::new();
        let of = |read: &Read, names: &BTreeMap<&str, BTreeSet<S>>| -> BTreeSet<S> {
            let mut out: BTreeSet<S> = source(read).into_iter().collect();
            if let Read::Name(name) = read {
                out.extend(names.get(name.as_str()).into_iter().flatten().cloned());
            }
            out
        };
        loop {
            let mut changed = false;
            for (bound, reads) in &self.binds {
                let from: BTreeSet<S> = reads.iter().flat_map(|r| of(r, &names)).collect();
                if from.is_empty() {
                    continue;
                }
                for name in bound {
                    let known = names.entry(name.as_str()).or_default();
                    let before = known.len();
                    known.extend(from.iter().cloned());
                    changed |= known.len() != before;
                }
            }
            if !changed {
                break;
            }
        }
        self.calls
            .iter()
            .filter(|(callee, _)| calls(callee))
            .flat_map(|(_, reads)| reads.iter().flat_map(|r| of(r, &names)))
            .collect()
    }
}

/// Reads a body's [`Flow`].
#[derive(Default)]
struct Flows(Flow);

/// What `expr` reads: each single name it names and each field of `self` it names.
fn reads_of(expr: &syn::Expr) -> Vec<Read> {
    #[derive(Default)]
    struct Reads(Vec<Read>);
    impl<'ast> Visit<'ast> for Reads {
        fn visit_item(&mut self, _item: &'ast syn::Item) {}
        fn visit_expr_path(&mut self, expr: &'ast syn::ExprPath) {
            if expr.qself.is_none() {
                if let Some(ident) = expr.path.get_ident() {
                    self.0.push(Read::Name(ident.unraw().to_string()));
                }
            }
        }
        fn visit_expr_field(&mut self, expr: &'ast syn::ExprField) {
            let of_self = matches!(&*expr.base, syn::Expr::Path(p) if p.path.is_ident("self"));
            if of_self {
                let name = match &expr.member {
                    syn::Member::Named(ident) => ident.unraw().to_string(),
                    syn::Member::Unnamed(index) => index.index.to_string(),
                };
                self.0.push(Read::SelfField(name));
            } else {
                visit::visit_expr_field(self, expr);
            }
        }
    }
    let mut reads = Reads::default();
    reads.visit_expr(expr);
    reads.0
}

/// The names `pat` binds.
fn bound_by(pat: &syn::Pat) -> Vec<String> {
    #[derive(Default)]
    struct Bound(Vec<String>);
    impl<'ast> Visit<'ast> for Bound {
        fn visit_pat_ident(&mut self, pat: &'ast syn::PatIdent) {
            self.0.push(pat.ident.unraw().to_string());
            visit::visit_pat_ident(self, pat);
        }
    }
    let mut bound = Bound::default();
    bound.visit_pat(pat);
    bound.0
}

impl<'ast> Visit<'ast> for Flows {
    fn visit_item(&mut self, _item: &'ast syn::Item) {}

    fn visit_local(&mut self, local: &'ast syn::Local) {
        if let Some(init) = &local.init {
            self.0
                .binds
                .push((bound_by(&local.pat), reads_of(&init.expr)));
        }
        visit::visit_local(self, local);
    }

    fn visit_expr_for_loop(&mut self, expr: &'ast syn::ExprForLoop) {
        self.0
            .binds
            .push((bound_by(&expr.pat), reads_of(&expr.expr)));
        visit::visit_expr_for_loop(self, expr);
    }

    fn visit_expr_let(&mut self, expr: &'ast syn::ExprLet) {
        self.0
            .binds
            .push((bound_by(&expr.pat), reads_of(&expr.expr)));
        visit::visit_expr_let(self, expr);
    }

    fn visit_expr_match(&mut self, expr: &'ast syn::ExprMatch) {
        let reads = reads_of(&expr.expr);
        for arm in &expr.arms {
            self.0.binds.push((bound_by(&arm.pat), reads.clone()));
        }
        visit::visit_expr_match(self, expr);
    }

    fn visit_expr_call(&mut self, expr: &'ast syn::ExprCall) {
        if let syn::Expr::Path(path) = &*expr.func {
            if let Some(last) = path.path.segments.last() {
                let reads = expr.args.iter().flat_map(reads_of).collect();
                self.0.calls.push((last.ident.unraw().to_string(), reads));
            }
        }
        visit::visit_expr_call(self, expr);
    }

    fn visit_expr_method_call(&mut self, expr: &'ast syn::ExprMethodCall) {
        let reads: Vec<Read> = std::iter::once(&*expr.receiver)
            .chain(expr.args.iter())
            .flat_map(reads_of)
            .collect();
        // A closure given to a method (`pages.iter().for_each(|page| ..)`) is handed what the
        // receiver reads.
        for arg in &expr.args {
            if let syn::Expr::Closure(closure) = arg {
                let names = closure.inputs.iter().flat_map(bound_by).collect();
                self.0.binds.push((names, reads_of(&expr.receiver)));
            }
        }
        self.0.calls.push((expr.method.unraw().to_string(), reads));
        visit::visit_expr_method_call(self, expr);
    }
}

/// A function or a method, outside a test build.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Function {
    /// The inline modules it is inside, outermost first.
    pub inline: Vec<String>,
    pub container: Container,
    pub name: String,
    /// Whether it takes `self` in some form.
    pub receiver: bool,
    /// The shape of each other parameter, in order.
    pub params: Vec<Shape>,
    /// What it returns, where it states it.
    pub output: Option<Shape>,
    /// The last segment of the path each struct expression of its body names (`Parts { .. }`;
    /// `Self { .. }` as `Self`), in the order of the text; the items its body declares are
    /// left out.
    pub builds: Vec<String>,
    /// The name each other parameter's pattern binds, in order; empty for a pattern of more.
    pub param_names: Vec<String>,
    /// Where its body passes what it reads.
    pub flow: Flow,
    /// Whether it is inside the body of another function.
    pub in_fn: bool,
    /// The offset of its name.
    pub at: usize,
}

/// What the types and statics of a file hold. Nothing that exists only in a test build is in it.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Shapes {
    pub sites: Vec<Site>,
    pub aliases: Vec<Alias>,
    pub defs: Vec<TypeDef>,
    pub uses: Vec<UseDecl>,
    pub mods: Vec<InlineMod>,
    pub copy_impls: Vec<CopyImpl>,
    pub clone_impls: Vec<CopyImpl>,
    pub assoc_types: Vec<AssocType>,
    pub variants: Vec<Variant>,
    pub constants: Vec<Constant>,
    pub functions: Vec<Function>,
    /// The predicates of the file's own `#![cfg(..)]` attributes.
    pub file_cfg: Vec<Cfg>,
}

impl Shapes {
    /// `text` read as a file of items, or, failing that, as the statements a file that another
    /// `include!`s holds; the error names the line the grammar stopped at.
    pub fn parse(text: &str) -> Result<Shapes, String> {
        let read = match syn::parse_file(text) {
            Ok(file) => Ok(Shapes::of_file(text, &file)),
            Err(file_error) => {
                let stmts = TokenStream::from_str(text)
                    .ok()
                    .and_then(|tokens| syn::Block::parse_within.parse2(tokens).ok());
                match stmts {
                    Some(stmts) => {
                        let mut reader = Reader {
                            text,
                            ..Reader::default()
                        };
                        for stmt in &stmts {
                            reader.visit_stmt(stmt);
                        }
                        Ok(reader.shapes)
                    }
                    None => Err(format!(
                        "line {}: {file_error}",
                        file_error.span().start().line
                    )),
                }
            }
        };
        // Every offset is a byte offset now; the thread's map from spans to the text is let go
        // of, as `Syntax::parse` lets it go.
        proc_macro2::extra::invalidate_current_thread_spans();
        read
    }

    /// What [`Shapes::parse`] reads of `text`, whose file is `file`.
    pub(crate) fn of_file(text: &str, file: &syn::File) -> Shapes {
        let mut reader = Reader {
            text,
            ..Reader::default()
        };
        if !cfg::requires_test(&file.attrs) {
            reader.shapes.file_cfg = cfg::predicates(&file.attrs);
            reader.visit_file(file);
        }
        reader.shapes
    }
}

/// The shape of `ty`.
pub fn shape_of(ty: &Type) -> Shape {
    match ty {
        Type::Path(path) => {
            let mut segments: Vec<Segment> = Vec::new();
            let mut trait_segments = 0;
            if let Some(qself) = &path.qself {
                segments.push(Segment {
                    ident: QUALIFIED.to_string(),
                    args: vec![shape_of(&qself.ty)],
                    as_trait: qself
                        .position
                        .checked_sub(1)
                        .and_then(|at| path.path.segments.iter().nth(at))
                        .map(|segment| segment.ident.unraw().to_string()),
                });
                trait_segments = qself.position;
            }
            segments.extend(
                path.path
                    .segments
                    .iter()
                    .skip(trait_segments)
                    .map(|segment| Segment {
                        ident: segment.ident.unraw().to_string(),
                        as_trait: None,
                        args: match &segment.arguments {
                            PathArguments::AngleBracketed(angle) => angle
                                .args
                                .iter()
                                .filter_map(|arg| match arg {
                                    GenericArgument::Type(ty) => Some(shape_of(ty)),
                                    GenericArgument::AssocType(assoc) => Some(shape_of(&assoc.ty)),
                                    _ => None,
                                })
                                .collect(),
                            PathArguments::Parenthesized(paren) => {
                                let mut args: Vec<Shape> =
                                    paren.inputs.iter().map(shape_of).collect();
                                if let ReturnType::Type(_, ty) = &paren.output {
                                    args.push(shape_of(ty));
                                }
                                args
                            }
                            PathArguments::None => Vec::new(),
                        },
                    }),
            );
            Shape::Path(segments)
        }
        Type::Array(array) => Shape::Array(Box::new(shape_of(&array.elem))),
        Type::Slice(slice) => Shape::Slice(Box::new(shape_of(&slice.elem))),
        Type::Reference(reference) => Shape::Ref {
            mutable: reference.mutability.is_some(),
            elem: Box::new(shape_of(&reference.elem)),
        },
        Type::Ptr(ptr) => Shape::Ptr(Box::new(shape_of(&ptr.elem))),
        Type::Tuple(tuple) => Shape::Tuple(tuple.elems.iter().map(shape_of).collect()),
        Type::Paren(paren) => shape_of(&paren.elem),
        Type::Group(group) => shape_of(&group.elem),
        Type::BareFn(_) => Shape::FnPtr,
        _ => Shape::Opaque,
    }
}

#[derive(Default)]
struct Reader<'t> {
    /// The text read, which an expression's value is cut from.
    text: &'t str,
    shapes: Shapes,
    /// The inline modules the visit is inside.
    inline: Vec<String>,
    /// How many function bodies the visit is inside.
    in_fn: usize,
    /// What each item the visit is inside declares into, innermost last.
    containers: Vec<Container>,
    /// The `cfg` predicates of the inline modules, the type and the variant the visit is inside.
    cfgs: Vec<Cfg>,
}

/// The generic parameters of `generics` that an argument names: its types and its values.
fn params_of(generics: &syn::Generics) -> Vec<Param> {
    generics
        .params
        .iter()
        .filter_map(|param| match param {
            syn::GenericParam::Type(ty) => Some(Param {
                name: ty.ident.unraw().to_string(),
                kind: ParamKind::Type,
                default: ty.default.as_ref().map(shape_of),
                bounds: trait_names(&ty.bounds)
                    .chain(bounds_in_where(generics, &ty.ident.unraw().to_string()))
                    .collect(),
            }),
            syn::GenericParam::Const(value) => Some(Param {
                name: value.ident.unraw().to_string(),
                kind: ParamKind::Const,
                default: None,
                bounds: Vec::new(),
            }),
            syn::GenericParam::Lifetime(_) => None,
        })
        .collect()
}

/// The traits among `bounds`, each by the last segment of its path.
fn trait_names(
    bounds: &syn::punctuated::Punctuated<syn::TypeParamBound, syn::token::Plus>,
) -> impl Iterator<Item = String> + '_ {
    bounds.iter().filter_map(|bound| match bound {
        syn::TypeParamBound::Trait(bound) => bound
            .path
            .segments
            .last()
            .map(|segment| segment.ident.unraw().to_string()),
        _ => None,
    })
}

/// The traits the `where` clause of `generics` bounds the type named `name` alone by
/// (`where G: Growth`, `where Self: Base`).
fn bounds_in_where<'g>(
    generics: &'g syn::Generics,
    name: &'g str,
) -> impl Iterator<Item = String> + 'g {
    generics
        .where_clause
        .iter()
        .flat_map(|clause| &clause.predicates)
        .filter_map(move |predicate| match predicate {
            syn::WherePredicate::Type(typed) => match &typed.bounded_ty {
                Type::Path(path)
                    if path.qself.is_none()
                        && path.path.segments.len() == 1
                        && path.path.segments[0].ident.unraw() == name =>
                {
                    Some(trait_names(&typed.bounds))
                }
                _ => None,
            },
            _ => None,
        })
        .flatten()
}

/// Each name `tree` binds under `prefix`, as (path, bind); a glob's bind is None.
fn use_paths(
    tree: &syn::UseTree,
    prefix: &mut Vec<String>,
    out: &mut Vec<(Vec<String>, Option<String>)>,
) {
    match tree {
        syn::UseTree::Path(path) => {
            prefix.push(path.ident.unraw().to_string());
            use_paths(&path.tree, prefix, out);
            prefix.pop();
        }
        syn::UseTree::Name(name) => {
            let name = name.ident.unraw().to_string();
            if name == "self" {
                if let Some(last) = prefix.last() {
                    out.push((prefix.clone(), Some(last.clone())));
                }
            } else {
                let mut path = prefix.clone();
                path.push(name.clone());
                out.push((path, Some(name)));
            }
        }
        syn::UseTree::Rename(rename) => {
            let bound = rename.rename.unraw().to_string();
            // `use Trait as _` brings a trait's methods in and binds no name.
            if bound == "_" {
                return;
            }
            let name = rename.ident.unraw().to_string();
            let mut path = prefix.clone();
            if name != "self" {
                path.push(name);
            }
            out.push((path, Some(bound)));
        }
        syn::UseTree::Glob(_) => out.push((prefix.clone(), None)),
        syn::UseTree::Group(group) => {
            for item in &group.items {
                use_paths(item, prefix, out);
            }
        }
    }
}

/// The value `expr` writes, cut from `text` where it is no literal.
fn value_of(expr: &syn::Expr, text: &str) -> Value {
    match expr {
        syn::Expr::Lit(lit) => match &lit.lit {
            syn::Lit::Int(int) => int
                .base10_parse::<i128>()
                .map_or_else(|_| expr_text(expr, text), Value::Int),
            syn::Lit::Str(string) => Value::Str(string.value()),
            syn::Lit::Bool(boolean) => Value::Bool(boolean.value),
            syn::Lit::Char(ch) => Value::Char(ch.value()),
            syn::Lit::ByteStr(bytes) => Value::Bytes(bytes.value()),
            syn::Lit::Byte(byte) => Value::Bytes(vec![byte.value()]),
            _ => expr_text(expr, text),
        },
        syn::Expr::Unary(unary) if matches!(unary.op, syn::UnOp::Neg(_)) => {
            match value_of(&unary.expr, text) {
                Value::Int(n) => Value::Int(-n),
                _ => expr_text(expr, text),
            }
        }
        syn::Expr::Cast(cast) => match value_of(&cast.expr, text) {
            Value::Int(n) => Value::Int(n),
            _ => expr_text(expr, text),
        },
        syn::Expr::Paren(paren) => value_of(&paren.expr, text),
        syn::Expr::Group(group) => value_of(&group.expr, text),
        syn::Expr::Reference(reference) => match value_of(&reference.expr, text) {
            list @ Value::List(_) => list,
            _ => expr_text(expr, text),
        },
        syn::Expr::Array(array) => {
            Value::List(array.elems.iter().map(|e| value_of(e, text)).collect())
        }
        syn::Expr::Tuple(tuple) => {
            Value::List(tuple.elems.iter().map(|e| value_of(e, text)).collect())
        }
        _ => expr_text(expr, text),
    }
}

/// An expression's text, each run of whitespace one space.
fn expr_text(expr: &syn::Expr, text: &str) -> Value {
    let range = syn::spanned::Spanned::span(expr).byte_range();
    let written = text.get(range).unwrap_or("");
    Value::Expr(written.split_whitespace().collect::<Vec<_>>().join(" "))
}

/// The last segment of each path a struct expression of a body names, past the items it declares.
#[derive(Default)]
struct Builds(Vec<String>);

impl<'ast> Visit<'ast> for Builds {
    fn visit_item(&mut self, _item: &'ast syn::Item) {}

    fn visit_expr_struct(&mut self, expr: &'ast syn::ExprStruct) {
        if let Some(last) = expr.path.segments.last() {
            self.0.push(last.ident.unraw().to_string());
        }
        visit::visit_expr_struct(self, expr);
    }
}

impl Reader<'_> {
    /// What the visit declares into now.
    fn container(&self) -> Container {
        self.containers.last().cloned().unwrap_or(Container::Module)
    }

    fn constant(
        &mut self,
        ident: &syn::Ident,
        is_static: bool,
        ty: &Type,
        value: Value,
        end: usize,
    ) {
        let name = ident.unraw().to_string();
        if name == "_" {
            return;
        }
        self.shapes.constants.push(Constant {
            inline: self.inline.clone(),
            container: self.container(),
            name,
            is_static,
            shape: shape_of(ty),
            value,
            in_fn: self.in_fn > 0,
            at: ident.span().byte_range().start,
            end,
        });
    }

    /// Reads a function's signature and body; `walk` visits it, inside a body of its own.
    fn function(
        &mut self,
        sig: &syn::Signature,
        block: Option<&syn::Block>,
        walk: impl FnOnce(&mut Self),
    ) {
        let mut builds = Builds::default();
        let mut flows = Flows::default();
        if let Some(block) = block {
            builds.visit_block(block);
            flows.visit_block(block);
        }
        self.shapes.functions.push(Function {
            inline: self.inline.clone(),
            container: self.container(),
            name: sig.ident.unraw().to_string(),
            receiver: sig.receiver().is_some(),
            params: sig
                .inputs
                .iter()
                .filter_map(|input| match input {
                    syn::FnArg::Typed(typed) => Some(shape_of(&typed.ty)),
                    syn::FnArg::Receiver(_) => None,
                })
                .collect(),
            output: match &sig.output {
                ReturnType::Type(_, ty) => Some(shape_of(ty)),
                ReturnType::Default => None,
            },
            builds: builds.0,
            param_names: sig
                .inputs
                .iter()
                .filter_map(|input| match input {
                    syn::FnArg::Typed(typed) => Some(match &*typed.pat {
                        syn::Pat::Ident(ident) => ident.ident.unraw().to_string(),
                        _ => String::new(),
                    }),
                    syn::FnArg::Receiver(_) => None,
                })
                .collect(),
            flow: flows.0,
            in_fn: self.in_fn > 0,
            at: sig.ident.span().byte_range().start,
        });
        self.in_fn += 1;
        self.containers.push(Container::Module);
        walk(self);
        self.containers.pop();
        self.in_fn -= 1;
    }

    fn def(
        &mut self,
        kind: DefKind,
        span: std::ops::Range<usize>,
        ident: &syn::Ident,
        generics: &syn::Generics,
        attrs: &[Attribute],
        alias: Option<Shape>,
    ) -> &mut TypeDef {
        self.shapes.defs.push(TypeDef {
            kind,
            name: ident.unraw().to_string(),
            inline: self.inline.clone(),
            in_fn: self.in_fn > 0,
            params: params_of(generics),
            at: ident.span().byte_range().start,
            item_start: span.start,
            end: span.end,
            derives_copy: cfg::derives(attrs, "Copy"),
            derives_clone: cfg::derives(attrs, "Clone"),
            cfg: self
                .cfgs
                .iter()
                .cloned()
                .chain(cfg::predicates(attrs))
                .collect(),
            transparent: cfg::repr_transparent(attrs),
            alias,
            supertraits: Vec::new(),
        });
        let pushed = self.shapes.defs.len() - 1;
        &mut self.shapes.defs[pushed]
    }

    fn site(&mut self, kind: SiteKind, item: String, field: String, at: usize, ty: &Type) {
        self.site_under(kind, item, field, at, ty, &[]);
    }

    fn site_under(
        &mut self,
        kind: SiteKind,
        item: String,
        field: String,
        at: usize,
        ty: &Type,
        attrs: &[Attribute],
    ) {
        self.shapes.sites.push(Site {
            kind,
            inline: self.inline.clone(),
            in_fn: self.in_fn > 0,
            item,
            field,
            at,
            shape: shape_of(ty),
            cfg: self
                .cfgs
                .iter()
                .cloned()
                .chain(cfg::predicates(attrs))
                .collect(),
        });
    }

    fn fields(&mut self, kind: SiteKind, item: &str, fields: &Fields) {
        let members: Vec<(String, &syn::Field)> = match fields {
            Fields::Named(named) => named
                .named
                .iter()
                .map(|f| {
                    let name = f.ident.as_ref().map(|i| i.unraw().to_string());
                    (name.unwrap_or_default(), f)
                })
                .collect(),
            Fields::Unnamed(unnamed) => unnamed
                .unnamed
                .iter()
                .enumerate()
                .map(|(index, f)| (index.to_string(), f))
                .collect(),
            Fields::Unit => Vec::new(),
        };
        for (name, field) in members {
            if cfg::requires_test(&field.attrs) {
                continue;
            }
            let at = syn::spanned::Spanned::span(field).byte_range().start;
            self.site_under(kind, item.to_string(), name, at, &field.ty, &field.attrs);
        }
    }

    /// A macro's body read as items, so what a `thread_local!` declares is read as the
    /// expansion holds it. A body that is no file of items (a `macro_rules!` template, an
    /// expression) declares nothing this reader can name.
    fn macro_body(&mut self, tokens: &TokenStream) {
        if let Ok(file) = syn::parse2::<syn::File>(tokens.clone()) {
            if !cfg::requires_test(&file.attrs) {
                for item in &file.items {
                    self.visit_item(item);
                }
            }
        }
    }
}

/// The attributes of an item, where it has them.
fn item_attrs(item: &syn::Item) -> &[Attribute] {
    match item {
        syn::Item::Const(i) => &i.attrs,
        syn::Item::Enum(i) => &i.attrs,
        syn::Item::Fn(i) => &i.attrs,
        syn::Item::ForeignMod(i) => &i.attrs,
        syn::Item::Impl(i) => &i.attrs,
        syn::Item::Macro(i) => &i.attrs,
        syn::Item::Mod(i) => &i.attrs,
        syn::Item::Static(i) => &i.attrs,
        syn::Item::Struct(i) => &i.attrs,
        syn::Item::Trait(i) => &i.attrs,
        syn::Item::Type(i) => &i.attrs,
        syn::Item::Union(i) => &i.attrs,
        syn::Item::Use(i) => &i.attrs,
        syn::Item::ExternCrate(i) => &i.attrs,
        _ => &[],
    }
}

impl<'ast> Visit<'ast> for Reader<'_> {
    fn visit_item(&mut self, item: &'ast syn::Item) {
        if cfg::requires_test(item_attrs(item)) {
            return;
        }
        visit::visit_item(self, item);
    }

    fn visit_impl_item(&mut self, item: &'ast syn::ImplItem) {
        let attrs: &[Attribute] = match item {
            syn::ImplItem::Const(i) => &i.attrs,
            syn::ImplItem::Fn(i) => &i.attrs,
            syn::ImplItem::Type(i) => &i.attrs,
            syn::ImplItem::Macro(i) => &i.attrs,
            _ => &[],
        };
        if !cfg::requires_test(attrs) {
            visit::visit_impl_item(self, item);
        }
    }

    fn visit_trait_item(&mut self, item: &'ast syn::TraitItem) {
        let attrs: &[Attribute] = match item {
            syn::TraitItem::Const(i) => &i.attrs,
            syn::TraitItem::Fn(i) => &i.attrs,
            syn::TraitItem::Type(i) => &i.attrs,
            syn::TraitItem::Macro(i) => &i.attrs,
            _ => &[],
        };
        if !cfg::requires_test(attrs) {
            visit::visit_trait_item(self, item);
        }
    }

    fn visit_stmt(&mut self, stmt: &'ast syn::Stmt) {
        let attrs: &[Attribute] = match stmt {
            syn::Stmt::Local(local) => &local.attrs,
            syn::Stmt::Macro(mac) => &mac.attrs,
            _ => &[],
        };
        if !cfg::requires_test(attrs) {
            visit::visit_stmt(self, stmt);
        }
    }

    fn visit_item_fn(&mut self, item: &'ast syn::ItemFn) {
        self.function(&item.sig, Some(&item.block), |reader| {
            visit::visit_item_fn(reader, item)
        });
    }

    fn visit_impl_item_fn(&mut self, item: &'ast syn::ImplItemFn) {
        self.function(&item.sig, Some(&item.block), |reader| {
            visit::visit_impl_item_fn(reader, item)
        });
    }

    fn visit_trait_item_fn(&mut self, item: &'ast syn::TraitItemFn) {
        self.function(&item.sig, item.default.as_ref(), |reader| {
            visit::visit_trait_item_fn(reader, item)
        });
    }

    fn visit_item_const(&mut self, item: &'ast syn::ItemConst) {
        let value = value_of(&item.expr, self.text);
        let end = syn::spanned::Spanned::span(item).byte_range().end;
        self.constant(&item.ident, false, &item.ty, value, end);
        visit::visit_item_const(self, item);
    }

    fn visit_impl_item_const(&mut self, item: &'ast syn::ImplItemConst) {
        let value = value_of(&item.expr, self.text);
        let end = syn::spanned::Spanned::span(item).byte_range().end;
        self.constant(&item.ident, false, &item.ty, value, end);
        visit::visit_impl_item_const(self, item);
    }

    fn visit_trait_item_const(&mut self, item: &'ast syn::TraitItemConst) {
        let value = item
            .default
            .as_ref()
            .map_or(Value::Expr(String::new()), |(_, expr)| {
                value_of(expr, self.text)
            });
        let end = syn::spanned::Spanned::span(item).byte_range().end;
        self.constant(&item.ident, false, &item.ty, value, end);
        visit::visit_trait_item_const(self, item);
    }

    fn visit_item_impl(&mut self, item: &'ast syn::ItemImpl) {
        if let Some((_, path, _)) = &item.trait_ {
            let trait_name = path
                .segments
                .last()
                .map(|segment| segment.ident.unraw().to_string())
                .unwrap_or_default();
            for impl_item in &item.items {
                let syn::ImplItem::Type(ty) = impl_item else {
                    continue;
                };
                if cfg::requires_test(&ty.attrs) {
                    continue;
                }
                self.shapes.assoc_types.push(AssocType {
                    inline: self.inline.clone(),
                    in_fn: self.in_fn > 0,
                    trait_name: trait_name.clone(),
                    self_shape: shape_of(&item.self_ty),
                    impl_params: params_of(&item.generics),
                    name: ty.ident.unraw().to_string(),
                    params: params_of(&ty.generics),
                    shape: shape_of(&ty.ty),
                    at: ty.ident.span().byte_range().start,
                });
            }
        }
        let implemented = item
            .trait_
            .as_ref()
            .and_then(|(_, path, _)| path.segments.last())
            .map(|segment| segment.ident.unraw().to_string());
        if let (Some(implemented), Type::Path(ty)) = (implemented, &*item.self_ty) {
            if let Some(last) = ty.path.segments.last() {
                let found = CopyImpl {
                    inline: self.inline.clone(),
                    name: last.ident.unraw().to_string(),
                };
                match implemented.as_str() {
                    "Copy" => self.shapes.copy_impls.push(found),
                    "Clone" => self.shapes.clone_impls.push(found),
                    _ => {}
                }
            }
        }
        self.containers.push(Container::Impl {
            self_ty: shape_of(&item.self_ty),
            implements: item.trait_.as_ref().map(|(_, path, _)| {
                shape_of(&Type::Path(syn::TypePath {
                    qself: None,
                    path: path.clone(),
                }))
            }),
        });
        visit::visit_item_impl(self, item);
        self.containers.pop();
    }

    fn visit_item_use(&mut self, item: &'ast syn::ItemUse) {
        let mut prefix = Vec::new();
        if item.leading_colon.is_some() {
            prefix.push("::".to_string());
        }
        let mut found = Vec::new();
        use_paths(&item.tree, &mut prefix, &mut found);
        for (path, bind) in found {
            self.shapes.uses.push(UseDecl {
                inline: self.inline.clone(),
                in_fn: self.in_fn > 0,
                path,
                bind,
            });
        }
    }

    fn visit_item_extern_crate(&mut self, item: &'ast syn::ItemExternCrate) {
        let name = item.ident.unraw().to_string();
        let bind = item
            .rename
            .as_ref()
            .map_or_else(|| name.clone(), |(_, rename)| rename.unraw().to_string());
        if bind != "_" {
            self.shapes.uses.push(UseDecl {
                inline: self.inline.clone(),
                in_fn: self.in_fn > 0,
                path: vec!["::".to_string(), name],
                bind: Some(bind),
            });
        }
    }

    fn visit_item_trait(&mut self, item: &'ast syn::ItemTrait) {
        self.def(
            DefKind::Trait,
            syn::spanned::Spanned::span(item).byte_range(),
            &item.ident,
            &item.generics,
            &item.attrs,
            None,
        )
        .supertraits = trait_names(&item.supertraits)
            .chain(bounds_in_where(&item.generics, "Self"))
            .collect();
        self.containers
            .push(Container::Trait(item.ident.unraw().to_string()));
        visit::visit_item_trait(self, item);
        self.containers.pop();
    }

    fn visit_item_mod(&mut self, item: &'ast syn::ItemMod) {
        if item.content.is_none() {
            return;
        }
        self.shapes.mods.push(InlineMod {
            inline: self.inline.clone(),
            name: item.ident.unraw().to_string(),
        });
        self.inline.push(item.ident.unraw().to_string());
        self.containers.push(Container::Module);
        let outer = self.cfgs.len();
        self.cfgs.extend(cfg::predicates(&item.attrs));
        visit::visit_item_mod(self, item);
        self.cfgs.truncate(outer);
        self.containers.pop();
        self.inline.pop();
    }

    fn visit_item_struct(&mut self, item: &'ast syn::ItemStruct) {
        self.def(
            DefKind::Struct,
            syn::spanned::Spanned::span(item).byte_range(),
            &item.ident,
            &item.generics,
            &item.attrs,
            None,
        );
        self.fields(
            SiteKind::Struct,
            &item.ident.unraw().to_string(),
            &item.fields,
        );
        visit::visit_item_struct(self, item);
    }

    fn visit_item_union(&mut self, item: &'ast syn::ItemUnion) {
        self.def(
            DefKind::Union,
            syn::spanned::Spanned::span(item).byte_range(),
            &item.ident,
            &item.generics,
            &item.attrs,
            None,
        );
        let fields = Fields::Named(item.fields.clone());
        self.fields(SiteKind::Union, &item.ident.unraw().to_string(), &fields);
        visit::visit_item_union(self, item);
    }

    fn visit_item_enum(&mut self, item: &'ast syn::ItemEnum) {
        self.def(
            DefKind::Enum,
            syn::spanned::Spanned::span(item).byte_range(),
            &item.ident,
            &item.generics,
            &item.attrs,
            None,
        );
        let name = item.ident.unraw().to_string();
        for variant in &item.variants {
            if cfg::requires_test(&variant.attrs) {
                continue;
            }
            self.shapes.variants.push(Variant {
                inline: self.inline.clone(),
                item: name.clone(),
                name: variant.ident.unraw().to_string(),
                fields: variant.fields.len(),
                discriminant: variant
                    .discriminant
                    .as_ref()
                    .map(|(_, expr)| value_of(expr, self.text)),
                in_fn: self.in_fn > 0,
                at: variant.ident.span().byte_range().start,
                end: syn::spanned::Spanned::span(variant).byte_range().end,
            });
            let item = format!("{name}::{}", variant.ident.unraw());
            let outer = self.cfgs.len();
            self.cfgs.extend(cfg::predicates(&variant.attrs));
            self.fields(SiteKind::Variant, &item, &variant.fields);
            self.cfgs.truncate(outer);
        }
        visit::visit_item_enum(self, item);
    }

    fn visit_item_static(&mut self, item: &'ast syn::ItemStatic) {
        let at = item.static_token.span.byte_range().start;
        self.site(
            SiteKind::Static,
            item.ident.unraw().to_string(),
            String::new(),
            at,
            &item.ty,
        );
        let value = value_of(&item.expr, self.text);
        let end = syn::spanned::Spanned::span(item).byte_range().end;
        self.constant(&item.ident, true, &item.ty, value, end);
        visit::visit_item_static(self, item);
    }

    fn visit_item_type(&mut self, item: &'ast syn::ItemType) {
        self.shapes.aliases.push(Alias {
            name: item.ident.unraw().to_string(),
            shape: shape_of(&item.ty),
        });
        self.def(
            DefKind::Alias,
            syn::spanned::Spanned::span(item).byte_range(),
            &item.ident,
            &item.generics,
            &item.attrs,
            Some(shape_of(&item.ty)),
        );
        visit::visit_item_type(self, item);
    }

    fn visit_item_foreign_mod(&mut self, _item: &'ast syn::ItemForeignMod) {
        // A foreign static is the other side's storage, named here.
    }

    fn visit_macro(&mut self, mac: &'ast syn::Macro) {
        self.macro_body(&mac.tokens);
    }
}

#[cfg(test)]
mod tests {
    use super::{Cfg, Container, DefKind, ParamKind, Shape, Shapes, SiteKind, Value};

    #[test]
    fn every_type_use_and_inline_module_is_read_with_where_it_is() {
        let text = "use crate::a::{B, c::D as E, f::*};\nuse ::dep::Row;\nextern crate alloc as heap;\n\
                    use self::g as _;\n\
                    /// A slot.\n#[derive(Clone, Copy)]\npub struct Slot<T, const N: usize, R = u8>(T, R);\n\
                    #[cfg_attr(test, derive(Copy))]\nenum Only { A }\n\
                    pub type Alias = Slot<u8, 4>;\n\
                    trait Tr {}\nunion U { a: u8 }\nimpl Copy for U {}\n\
                    mod inner { struct Deep; }\n\
                    fn body() { struct Local; use x::Y; }\n";
        let shapes = parse(text);
        let defs: Vec<(DefKind, String, bool, bool)> = shapes
            .defs
            .iter()
            .map(|d| {
                (
                    d.kind,
                    format!("{}{}", d.inline.join("::"), d.name),
                    d.in_fn,
                    d.derives_copy,
                )
            })
            .collect();
        assert_eq!(
            defs,
            [
                (DefKind::Struct, "Slot".to_string(), false, true),
                (DefKind::Enum, "Only".to_string(), false, false),
                (DefKind::Alias, "Alias".to_string(), false, false),
                (DefKind::Trait, "Tr".to_string(), false, false),
                (DefKind::Union, "U".to_string(), false, false),
                (DefKind::Struct, "innerDeep".to_string(), false, false),
                (DefKind::Struct, "Local".to_string(), true, false),
            ]
        );
        let slot = &shapes.defs[0];
        let params: Vec<(&str, ParamKind, bool)> = slot
            .params
            .iter()
            .map(|p| (p.name.as_str(), p.kind, p.default.is_some()))
            .collect();
        assert_eq!(
            params,
            [
                ("T", ParamKind::Type, false),
                ("N", ParamKind::Const, false),
                ("R", ParamKind::Type, true)
            ]
        );
        assert!(text[slot.item_start..].starts_with("/// A slot."));
        assert!(text[..slot.end].ends_with("(T, R);"));
        assert!(shapes.defs[2].alias.is_some());
        let uses: Vec<(String, Option<&str>, bool)> = shapes
            .uses
            .iter()
            .map(|u| (u.path.join("::"), u.bind.as_deref(), u.in_fn))
            .collect();
        assert_eq!(
            uses,
            [
                ("crate::a::B".to_string(), Some("B"), false),
                ("crate::a::c::D".to_string(), Some("E"), false),
                ("crate::a::f".to_string(), None, false),
                ("::::dep::Row".to_string(), Some("Row"), false),
                ("::::alloc".to_string(), Some("heap"), false),
                ("x::Y".to_string(), Some("Y"), true),
            ]
        );
        let copies: Vec<&str> = shapes.copy_impls.iter().map(|c| c.name.as_str()).collect();
        assert_eq!(copies, ["U"]);
        let mods: Vec<&str> = shapes.mods.iter().map(|m| m.name.as_str()).collect();
        assert_eq!(mods, ["inner"]);
        let assoc = parse(
            "impl<A> Parts for Rows<A> {\n    type Row = Peer;\n    type Told<K> = Vec<K>;\n    \
             #[cfg(test)]\n    type Probe = u8;\n    fn f() {}\n}\nimpl Rows<u8> {}\n",
        )
        .assoc_types;
        let read: Vec<(&str, &str, usize, usize, String)> = assoc
            .iter()
            .map(|a| {
                (
                    a.trait_name.as_str(),
                    a.name.as_str(),
                    a.impl_params.len(),
                    a.params.len(),
                    format!("{:?}", a.self_shape.last().map(|s| s.ident.as_str())),
                )
            })
            .collect();
        assert_eq!(
            read,
            [
                ("Parts", "Row", 1, 0, "Some(\"Rows\")".to_string()),
                ("Parts", "Told", 1, 1, "Some(\"Rows\")".to_string()),
            ]
        );
    }

    fn parse(text: &str) -> Shapes {
        Shapes::parse(text).expect("the fixture parses")
    }

    /// Each site as `item.field`, in the order of the text.
    fn names(shapes: &Shapes) -> Vec<String> {
        shapes
            .sites
            .iter()
            .map(|site| {
                format!(
                    "{}{}.{}",
                    site.inline
                        .iter()
                        .map(|m| format!("{m}::"))
                        .collect::<String>(),
                    site.item,
                    site.field
                )
            })
            .collect()
    }

    #[test]
    fn every_field_of_a_struct_a_variant_and_a_union_and_every_static_is_a_site() {
        let shapes = parse(
            "pub struct A<T: B<u8>> where T: Clone {\n    pub rows: Vec<\n        Row,\n    >,\n    n: u8,\n}\n\
             struct P(pub [Slot; 4], u8);\n\
             enum E { Run { held: BTreeMap<u64, Row> }, Wait(Option<u8>), Idle }\n\
             union U { a: u32, b: f32 }\n\
             static mut TABLE: Mutex<Vec<Row>> = Mutex::new(Vec::new());\n\
             mod inner { pub(crate) struct C { c: u8 } }\n",
        );
        assert_eq!(
            names(&shapes),
            [
                "A.rows",
                "A.n",
                "P.0",
                "P.1",
                "E::Run.held",
                "E::Wait.0",
                "U.a",
                "U.b",
                "TABLE.",
                "inner::C.c"
            ]
        );
        let kinds: Vec<SiteKind> = shapes.sites.iter().map(|s| s.kind).collect();
        assert_eq!(kinds[4], SiteKind::Variant);
        assert_eq!(kinds[6], SiteKind::Union);
        assert_eq!(kinds[8], SiteKind::Static);
    }

    #[test]
    fn what_exists_only_in_a_test_build_is_no_site() {
        let shapes = parse(
            "struct A { a: u8, #[cfg(test)] b: Vec<Row> }\n\
             #[cfg(test)]\nmod tests { struct T { t: Vec<Row> } }\n\
             #[cfg(all(test, feature = \"x\"))]\nstatic S: u8 = 0;\n\
             enum E { #[cfg(test)] Probe(Vec<Row>), Live(u8) }\n\
             fn f() { #[cfg(test)] static IN: u8 = 0; static OUT: u8 = 0; }\n",
        );
        assert_eq!(names(&shapes), ["A.a", "E::Live.0", "OUT."]);
        assert_eq!(
            parse("#![cfg(test)]\nstruct A { a: u8 }\n").sites,
            Vec::new()
        );
    }

    #[test]
    fn a_cfg_predicate_is_read_for_what_a_build_s_features_decide() {
        let shapes = parse(
            "#[cfg(all(feature = \"a\", not(feature = \"b\")))]\nstruct A;\n\
             #[cfg(any(feature = \"a\", unix))]\nstruct B;\n\
             #[cfg(any(test, feature = \"b\"))]\nstruct C;\n\
             #[cfg(feature = \"m\")]\nmod m { struct D { #[cfg(feature = \"a\")] d: u8 } }\n",
        );
        let holds = |name: &str, on: &[&str]| -> Vec<Option<bool>> {
            let on: std::collections::BTreeSet<String> = on.iter().map(|f| f.to_string()).collect();
            let def = shapes
                .defs
                .iter()
                .find(|d| d.name == name)
                .expect("defined");
            def.cfg.iter().map(|c| c.holds(&on)).collect()
        };
        assert_eq!(holds("A", &["a"]), [Some(true)]);
        assert_eq!(holds("A", &["a", "b"]), [Some(false)]);
        // A predicate the target decides is left to the build, unless a feature decides it.
        assert_eq!(holds("B", &[]), [None]);
        assert_eq!(holds("B", &["a"]), [Some(true)]);
        // No shipped build is a test build.
        assert_eq!(holds("C", &[]), [Some(false)]);
        assert_eq!(holds("D", &["m"]), [Some(true)]);
        let d = shapes
            .sites
            .iter()
            .find(|s| s.item == "D")
            .expect("a field");
        assert_eq!(
            d.cfg,
            [Cfg::Feature("m".to_string()), Cfg::Feature("a".to_string())]
        );
    }

    #[test]
    fn a_static_a_macro_declares_and_an_alias_are_read() {
        let shapes = parse(
            "thread_local! { static SEEN: RefCell<Vec<Row>> = RefCell::new(Vec::new()); }\n\
             macro_rules! m { ($n:ident) => { struct $n { x: Vec<u8> } }; }\n\
             type Rows = heapless::Vec<Row, 8>;\n",
        );
        assert_eq!(names(&shapes), ["SEEN."]);
        assert_eq!(shapes.aliases.len(), 1);
        assert_eq!(shapes.aliases[0].name, "Rows");
    }

    #[test]
    fn a_parameter_s_bounds_and_a_trait_s_supertraits_are_read_by_their_last_segments() {
        let shapes = parse(
            "struct A<T: core::fmt::Debug + Clone, U> where U: crate::Growth, T: Send { t: T, u: U }\n\
             trait B: Base where Self: other::More {}\n",
        );
        let def = |name: &str| {
            shapes
                .defs
                .iter()
                .find(|def| def.name == name)
                .expect("the item is read")
        };
        let bounds: Vec<(&str, Vec<String>)> = def("A")
            .params
            .iter()
            .map(|param| (param.name.as_str(), param.bounds.clone()))
            .collect();
        assert_eq!(
            bounds,
            [
                (
                    "T",
                    vec!["Debug".to_string(), "Clone".into(), "Send".into()]
                ),
                ("U", vec!["Growth".to_string()]),
            ]
        );
        assert_eq!(def("B").supertraits, ["Base", "More"]);
    }

    #[test]
    fn a_qualified_path_keeps_its_type_and_the_associated_types_read_of_it() {
        let shapes = parse("struct A<P> { a: <P as crate::Storage>::Column<Row, 4> }\n");
        let segment = |ident: &str, args: Vec<Shape>| super::Segment {
            ident: ident.to_string(),
            args,
            as_trait: None,
        };
        assert_eq!(
            shapes.sites[0].shape,
            Shape::Path(vec![
                super::Segment {
                    as_trait: Some("Storage".to_string()),
                    ..segment(
                        super::QUALIFIED,
                        vec![Shape::Path(vec![segment("P", vec![])])]
                    )
                },
                segment("Column", vec![Shape::Path(vec![segment("Row", vec![])])]),
            ])
        );
    }

    #[test]
    fn a_constant_a_discriminant_and_a_function_are_read_with_their_values() {
        let text = "pub const LEASE_MS: u32 = 10_000;\nstatic NAMES: &[&str] = &[\"a\", \"b\"];\n\
                    const NEG: i8 = -(4) as i8;\nconst SUM: usize = A  +\n B;\n\
                    #[repr(u8)]\nenum Kind { Put = 0x10, Delete, Query(u8) }\n\
                    struct Parts { k: u8 }\nstruct Sample { k: u8 }\n\
                    impl From<&Sample> for Parts {\n    const BASE: usize = 3;\n\
                    fn from(s: &Sample) -> Self { fn inner() -> Sample { Sample { k: 0 } } Self { k: s.k } }\n}\n\
                    trait Codec { const TAG: u8; fn tag(&self) -> u8 { Self::TAG } }\n\
                    #[cfg(test)]\nconst ORACLE: u32 = 10_000;\n";
        let shapes = parse(text);
        let constants: Vec<(&str, &Value, String)> = shapes
            .constants
            .iter()
            .map(|c| (c.name.as_str(), &c.value, format!("{:?}", c.container)))
            .collect();
        assert_eq!(constants.len(), 6, "{constants:?}");
        assert_eq!(constants[0].1, &Value::Int(10_000));
        assert_eq!(
            constants[1].1,
            &Value::List(vec![Value::Str("a".into()), Value::Str("b".into())])
        );
        assert_eq!(constants[2].1, &Value::Int(-4));
        assert_eq!(constants[3].1, &Value::Expr("A + B".to_string()));
        assert_eq!(constants[4].0, "BASE");
        assert!(constants[4].2.starts_with("Impl"), "{}", constants[4].2);
        assert_eq!(constants[5].0, "TAG");
        assert_eq!(constants[5].1, &Value::Expr(String::new()));
        assert_eq!(constants[5].2, "Trait(\"Codec\")");
        let first = &shapes.constants[0];
        assert_eq!(&text[first.at..first.end], "LEASE_MS: u32 = 10_000;");
        let variants: Vec<(&str, usize, Option<&Value>)> = shapes
            .variants
            .iter()
            .map(|v| (v.name.as_str(), v.fields, v.discriminant.as_ref()))
            .collect();
        assert_eq!(
            variants,
            vec![
                ("Put", 0, Some(&Value::Int(16))),
                ("Delete", 0, None),
                ("Query", 1, None)
            ]
        );
        // name, receiver, parameters, output, struct names built, inside a function
        type Seen<'s> = (&'s str, bool, usize, bool, &'s [String], bool);
        let functions: Vec<Seen> = shapes
            .functions
            .iter()
            .map(|f| {
                (
                    f.name.as_str(),
                    f.receiver,
                    f.params.len(),
                    f.output.is_some(),
                    f.builds.as_slice(),
                    f.in_fn,
                )
            })
            .collect();
        let self_only = ["Self".to_string()];
        let sample = ["Sample".to_string()];
        assert_eq!(
            functions,
            vec![
                ("from", false, 1, true, &self_only[..], false),
                ("inner", false, 0, true, &sample[..], true),
                ("tag", true, 0, true, &[][..], false),
            ]
        );
        let Container::Impl { implements, .. } = &shapes.functions[0].container else {
            panic!("a method of an impl is in it");
        };
        assert!(implements.is_some());
        assert_eq!(shapes.functions[1].container, Container::Module);
    }

    #[test]
    fn a_shape_keeps_each_segment_and_its_type_arguments() {
        let shapes = parse(
            "struct A<'a> { a: &'a mut [core::cell::Cell<Row>], b: Box<[u8]>, c: *const [T; N], \
             d: fn(u8) -> u8, e: (u8, Vec<Row>), f: &'a dyn Tr }\n",
        );
        let shape = |i: usize| shapes.sites[i].shape.clone();
        let path = |ident: &str, args: Vec<Shape>| {
            Shape::Path(vec![super::Segment {
                ident: ident.to_string(),
                args,
                as_trait: None,
            }])
        };
        assert_eq!(
            shape(0),
            Shape::Ref {
                mutable: true,
                elem: Box::new(Shape::Slice(Box::new(Shape::Path(vec![
                    super::Segment {
                        ident: "core".into(),
                        args: vec![],
                        as_trait: None,
                    },
                    super::Segment {
                        ident: "cell".into(),
                        args: vec![],
                        as_trait: None,
                    },
                    super::Segment {
                        ident: "Cell".into(),
                        args: vec![path("Row", vec![])],
                        as_trait: None,
                    },
                ]))))
            }
        );
        assert_eq!(
            shape(1),
            path("Box", vec![Shape::Slice(Box::new(path("u8", vec![])))])
        );
        assert_eq!(
            shape(2),
            Shape::Ptr(Box::new(Shape::Array(Box::new(path("T", vec![])))))
        );
        assert_eq!(shape(3), Shape::FnPtr);
        assert_eq!(
            shape(4),
            Shape::Tuple(vec![
                path("u8", vec![]),
                path("Vec", vec![path("Row", vec![])])
            ])
        );
        assert_eq!(
            shape(5),
            Shape::Ref {
                mutable: false,
                elem: Box::new(Shape::Opaque)
            }
        );
        assert_eq!(shapes.sites[0].shape.last(), None);
    }
}

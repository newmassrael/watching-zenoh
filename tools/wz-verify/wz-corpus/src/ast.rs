// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
//! CPython 3.12's abstract syntax tree, as much of it as the planner reads: every node kind
//! `ast.parse` makes, each with its position, held in one arena so a node's identity (Python's
//! `id(node)`) is its index. `children` follows each node's `_fields` in their order, which is
//! `ast.iter_child_nodes`'s; the context and operator singletons are left out (nothing reads them
//! as nodes, only as a field of their parent).

pub use crate::pytok::Span;

pub type Id = usize;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Ctx {
    Load,
    Store,
    Del,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BinOpKind {
    Add,
    Sub,
    Mult,
    MatMult,
    Div,
    Mod,
    Pow,
    LShift,
    RShift,
    BitOr,
    BitXor,
    BitAnd,
    FloorDiv,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CmpOp {
    Eq,
    NotEq,
    Lt,
    LtE,
    Gt,
    GtE,
    Is,
    IsNot,
    In,
    NotIn,
}

/// A constant's value.
#[derive(Clone, Debug, PartialEq)]
pub enum C {
    Str(String),
    Bytes,
    /// None when it does not fit
    Int(Option<i128>),
    Float(f64),
    Complex,
    True,
    False,
    None,
    Ellipsis,
}

impl C {
    /// `value == 1` in Python (`True == 1`, `1.0 == 1`).
    pub fn equals_one(&self) -> bool {
        matches!(self, C::Int(Some(1)) | C::True) || matches!(self, C::Float(f) if *f == 1.0)
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum K {
    Module {
        body: Vec<Id>,
    },
    FunctionDef {
        name: String,
        args: Id,
        body: Vec<Id>,
        decorators: Vec<Id>,
        returns: Option<Id>,
        type_params: Vec<Id>,
        is_async: bool,
    },
    ClassDef {
        name: String,
        bases: Vec<Id>,
        keywords: Vec<Id>,
        body: Vec<Id>,
        decorators: Vec<Id>,
        type_params: Vec<Id>,
    },
    Return(Option<Id>),
    Delete(Vec<Id>),
    Assign {
        targets: Vec<Id>,
        value: Id,
    },
    TypeAlias {
        name: Id,
        type_params: Vec<Id>,
        value: Id,
    },
    AugAssign {
        target: Id,
        op: BinOpKind,
        value: Id,
    },
    AnnAssign {
        target: Id,
        annotation: Id,
        value: Option<Id>,
        /// a plain name, not in parentheses
        simple: bool,
    },
    For {
        target: Id,
        iter: Id,
        body: Vec<Id>,
        orelse: Vec<Id>,
        is_async: bool,
    },
    While {
        test: Id,
        body: Vec<Id>,
        orelse: Vec<Id>,
    },
    If {
        test: Id,
        body: Vec<Id>,
        orelse: Vec<Id>,
    },
    With {
        items: Vec<Id>,
        body: Vec<Id>,
        is_async: bool,
    },
    Match {
        subject: Id,
        cases: Vec<Id>,
    },
    Raise {
        exc: Option<Id>,
        cause: Option<Id>,
    },
    Try {
        body: Vec<Id>,
        handlers: Vec<Id>,
        orelse: Vec<Id>,
        finalbody: Vec<Id>,
        star: bool,
    },
    Assert {
        test: Id,
        msg: Option<Id>,
    },
    Import(Vec<Id>),
    ImportFrom {
        module: Option<String>,
        names: Vec<Id>,
        level: u32,
    },
    Global(Vec<String>),
    Nonlocal(Vec<String>),
    Expr(Id),
    Pass,
    Break,
    Continue,
    BoolOp {
        values: Vec<Id>,
    },
    NamedExpr {
        target: Id,
        value: Id,
    },
    BinOp {
        left: Id,
        op: BinOpKind,
        right: Id,
    },
    UnaryOp {
        operand: Id,
    },
    Lambda {
        args: Id,
        body: Id,
    },
    IfExp {
        test: Id,
        body: Id,
        orelse: Id,
    },
    Dict {
        keys: Vec<Option<Id>>,
        values: Vec<Id>,
    },
    Set(Vec<Id>),
    ListComp {
        elt: Id,
        generators: Vec<Id>,
    },
    SetComp {
        elt: Id,
        generators: Vec<Id>,
    },
    DictComp {
        key: Id,
        value: Id,
        generators: Vec<Id>,
    },
    GeneratorExp {
        elt: Id,
        generators: Vec<Id>,
    },
    Await(Id),
    Yield(Option<Id>),
    YieldFrom(Id),
    Compare {
        left: Id,
        ops: Vec<CmpOp>,
        comparators: Vec<Id>,
    },
    Call {
        func: Id,
        args: Vec<Id>,
        keywords: Vec<Id>,
    },
    FormattedValue {
        value: Id,
        conversion: i32,
        format_spec: Option<Id>,
    },
    JoinedStr(Vec<Id>),
    Constant(C),
    Attribute {
        value: Id,
        attr: String,
        ctx: Ctx,
    },
    Subscript {
        value: Id,
        slice: Id,
        ctx: Ctx,
    },
    Starred {
        value: Id,
        ctx: Ctx,
    },
    Name {
        id: String,
        ctx: Ctx,
    },
    List {
        elts: Vec<Id>,
        ctx: Ctx,
    },
    Tuple {
        elts: Vec<Id>,
        ctx: Ctx,
    },
    Slice {
        lower: Option<Id>,
        upper: Option<Id>,
        step: Option<Id>,
    },
    Comprehension {
        target: Id,
        iter: Id,
        ifs: Vec<Id>,
        is_async: bool,
    },
    ExceptHandler {
        type_: Option<Id>,
        name: Option<String>,
        body: Vec<Id>,
    },
    Arguments {
        posonly: Vec<Id>,
        args: Vec<Id>,
        vararg: Option<Id>,
        kwonly: Vec<Id>,
        kw_defaults: Vec<Option<Id>>,
        kwarg: Option<Id>,
        defaults: Vec<Id>,
    },
    Arg {
        name: String,
        annotation: Option<Id>,
    },
    Keyword {
        arg: Option<String>,
        value: Id,
    },
    Alias {
        name: String,
        asname: Option<String>,
    },
    WithItem {
        context: Id,
        vars: Option<Id>,
    },
    MatchCase {
        pattern: Id,
        guard: Option<Id>,
        body: Vec<Id>,
    },
    MatchValue(Id),
    MatchSingleton(C),
    MatchSequence(Vec<Id>),
    MatchMapping {
        keys: Vec<Id>,
        patterns: Vec<Id>,
        rest: Option<String>,
    },
    MatchClass {
        cls: Id,
        patterns: Vec<Id>,
        kwd_attrs: Vec<String>,
        kwd_patterns: Vec<Id>,
    },
    MatchStar(Option<String>),
    MatchAs {
        pattern: Option<Id>,
        name: Option<String>,
    },
    MatchOr(Vec<Id>),
    TypeVar {
        name: String,
        bound: Option<Id>,
    },
    ParamSpec(String),
    TypeVarTuple(String),
}

#[derive(Clone, Debug, PartialEq)]
pub struct Node {
    pub kind: K,
    /// `lineno` through `end_col_offset`; read through [`Tree::span`], which knows the kinds
    /// that have none
    pub span: Span,
}

/// A parsed module: the arena and its root.
#[derive(Clone, Debug, Default)]
pub struct Tree {
    pub nodes: Vec<Node>,
    pub root: Id,
}

impl Tree {
    pub fn add(&mut self, kind: K, span: Span) -> Id {
        self.nodes.push(Node { kind, span });
        self.nodes.len() - 1
    }

    pub fn kind(&self, id: Id) -> &K {
        &self.nodes[id].kind
    }

    /// `lineno`, 1-based (0 for the module).
    pub fn line(&self, id: Id) -> u32 {
        self.nodes[id].span.line
    }

    /// `lineno`, `col_offset`, `end_lineno` and `end_col_offset`, as CPython gives them; none
    /// for the kinds that have no position there (the module, `arguments`, `comprehension`,
    /// `withitem`, `match_case`).
    pub fn span(&self, id: Id) -> Option<Span> {
        match self.kind(id) {
            K::Module { .. }
            | K::Arguments { .. }
            | K::Comprehension { .. }
            | K::WithItem { .. }
            | K::MatchCase { .. } => None,
            _ => Some(self.nodes[id].span),
        }
    }

    /// The module's top-level statements.
    pub fn body(&self) -> &[Id] {
        match self.kind(self.root) {
            K::Module { body } => body,
            _ => &[],
        }
    }

    /// `ast.iter_child_nodes`.
    pub fn children(&self, id: Id) -> Vec<Id> {
        let mut out: Vec<Id> = Vec::new();
        let o = |out: &mut Vec<Id>, x: &Option<Id>| out.extend(x.iter().copied());
        match self.kind(id) {
            K::Module { body } => out.extend(body),
            K::FunctionDef {
                args,
                body,
                decorators,
                returns,
                type_params,
                ..
            } => {
                out.push(*args);
                out.extend(body);
                out.extend(decorators);
                o(&mut out, returns);
                out.extend(type_params);
            }
            K::ClassDef {
                bases,
                keywords,
                body,
                decorators,
                type_params,
                ..
            } => {
                out.extend(bases);
                out.extend(keywords);
                out.extend(body);
                out.extend(decorators);
                out.extend(type_params);
            }
            K::Return(v) | K::Yield(v) => o(&mut out, v),
            K::Delete(v)
            | K::Import(v)
            | K::BoolOp { values: v }
            | K::Set(v)
            | K::JoinedStr(v)
            | K::MatchSequence(v)
            | K::MatchOr(v) => out.extend(v),
            K::Assign { targets, value } => {
                out.extend(targets);
                out.push(*value);
            }
            K::TypeAlias {
                name,
                type_params,
                value,
            } => {
                out.push(*name);
                out.extend(type_params);
                out.push(*value);
            }
            K::AugAssign { target, value, .. } => out.extend([*target, *value]),
            K::AnnAssign {
                target,
                annotation,
                value,
                ..
            } => {
                out.extend([*target, *annotation]);
                o(&mut out, value);
            }
            K::For {
                target,
                iter,
                body,
                orelse,
                ..
            } => {
                out.extend([*target, *iter]);
                out.extend(body);
                out.extend(orelse);
            }
            K::While { test, body, orelse } | K::If { test, body, orelse } => {
                out.push(*test);
                out.extend(body);
                out.extend(orelse);
            }
            K::With { items, body, .. } => {
                out.extend(items);
                out.extend(body);
            }
            K::Match { subject, cases } => {
                out.push(*subject);
                out.extend(cases);
            }
            K::Raise { exc, cause } => {
                o(&mut out, exc);
                o(&mut out, cause);
            }
            K::Try {
                body,
                handlers,
                orelse,
                finalbody,
                ..
            } => {
                out.extend(body);
                out.extend(handlers);
                out.extend(orelse);
                out.extend(finalbody);
            }
            K::Assert { test, msg } => {
                out.push(*test);
                o(&mut out, msg);
            }
            K::ImportFrom { names, .. } => out.extend(names),
            K::Global(_)
            | K::Nonlocal(_)
            | K::Pass
            | K::Break
            | K::Continue
            | K::Constant(_)
            | K::Name { .. } => {}
            K::Alias { .. }
            | K::MatchSingleton(_)
            | K::MatchStar(_)
            | K::ParamSpec(_)
            | K::TypeVarTuple(_) => {}
            K::Expr(v)
            | K::Await(v)
            | K::YieldFrom(v)
            | K::UnaryOp { operand: v }
            | K::MatchValue(v) => out.push(*v),
            K::Attribute { value, .. } | K::Starred { value, .. } | K::Keyword { value, .. } => {
                out.push(*value)
            }
            K::NamedExpr { target, value } => out.extend([*target, *value]),
            K::BinOp { left, right, .. } => out.extend([*left, *right]),
            K::Lambda { args, body } => out.extend([*args, *body]),
            K::IfExp { test, body, orelse } => out.extend([*test, *body, *orelse]),
            K::Dict { keys, values } => {
                out.extend(keys.iter().flatten());
                out.extend(values);
            }
            K::ListComp { elt, generators }
            | K::SetComp { elt, generators }
            | K::GeneratorExp { elt, generators } => {
                out.push(*elt);
                out.extend(generators);
            }
            K::DictComp {
                key,
                value,
                generators,
            } => {
                out.extend([*key, *value]);
                out.extend(generators);
            }
            K::Compare {
                left, comparators, ..
            } => {
                out.push(*left);
                out.extend(comparators);
            }
            K::Call {
                func,
                args,
                keywords,
            } => {
                out.push(*func);
                out.extend(args);
                out.extend(keywords);
            }
            K::FormattedValue {
                value, format_spec, ..
            } => {
                out.push(*value);
                o(&mut out, format_spec);
            }
            K::Subscript { value, slice, .. } => out.extend([*value, *slice]),
            K::List { elts, .. } | K::Tuple { elts, .. } => out.extend(elts),
            K::Slice { lower, upper, step } => {
                o(&mut out, lower);
                o(&mut out, upper);
                o(&mut out, step);
            }
            K::Comprehension {
                target, iter, ifs, ..
            } => {
                out.extend([*target, *iter]);
                out.extend(ifs);
            }
            K::ExceptHandler { type_, body, .. } => {
                o(&mut out, type_);
                out.extend(body);
            }
            K::Arguments {
                posonly,
                args,
                vararg,
                kwonly,
                kw_defaults,
                kwarg,
                defaults,
            } => {
                out.extend(posonly);
                out.extend(args);
                o(&mut out, vararg);
                out.extend(kwonly);
                out.extend(kw_defaults.iter().flatten());
                o(&mut out, kwarg);
                out.extend(defaults);
            }
            K::Arg { annotation, .. } => o(&mut out, annotation),
            K::WithItem { context, vars } => {
                out.push(*context);
                o(&mut out, vars);
            }
            K::MatchCase {
                pattern,
                guard,
                body,
            } => {
                out.push(*pattern);
                o(&mut out, guard);
                out.extend(body);
            }
            K::MatchMapping { keys, patterns, .. } => {
                out.extend(keys);
                out.extend(patterns);
            }
            K::MatchClass {
                cls,
                patterns,
                kwd_patterns,
                ..
            } => {
                out.push(*cls);
                out.extend(patterns);
                out.extend(kwd_patterns);
            }
            K::MatchAs { pattern, .. } => o(&mut out, pattern),
            K::TypeVar { bound, .. } => o(&mut out, bound),
        }
        out
    }

    /// `ast.walk`: breadth first, the node itself first.
    pub fn walk(&self, id: Id) -> Vec<Id> {
        let mut out = Vec::new();
        let mut todo = std::collections::VecDeque::from([id]);
        while let Some(n) = todo.pop_front() {
            todo.extend(self.children(n));
            out.push(n);
        }
        out
    }

    /// The string of a `Constant` str node.
    pub fn const_str(&self, id: Id) -> Option<&str> {
        match self.kind(id) {
            K::Constant(C::Str(s)) => Some(s),
            _ => None,
        }
    }

    /// The id of a `Name` node.
    pub fn name_id(&self, id: Id) -> Option<&str> {
        match self.kind(id) {
            K::Name { id, .. } => Some(id),
            _ => None,
        }
    }
}

// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The probe of the owned-type rule, written from the header a C program compiles against: every
//! type the header declares a null of (`*_internal_<name>_null` of a `*_owned_<name>_t`) is walked,
//! so a type the header gains is walked without a line naming it, and a type whose doors a
//! library lacks fails the probe's link against that library.
//!
//! Each type is walked through the rule both presets state, zenoh-pico's
//! (`vendor/zenoh-pico/include/zenoh-pico/api/olv_macros.h` @ `*obj = src->_this;`) and zenoh-c's
//! (its header's `z_<name>_take`, which copies the value and nulls the source): a null, what the
//! check says of it, a move of that gravestone over a junk target, what the check says of both,
//! and a drop of each gravestone. A closure, whose constructor every type of it shapes alike, is
//! made live too: what the check says of it, of both sides of its move, what each drop lets go
//! of, and what the check says of one made with no call. A type the header declares no check, take
//! or drop of is named and left there, the same on both arms.
//!
//! The probe prints the answers and asserts none of them: the reference library's are the
//! expected ones.

use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::path::Path;
use std::process::Command;

use crate::bounded::BoundedOutput as _;

/// The header's text after the C preprocessor: `cc -E` with `args` on a program of one line that
/// includes `header`, written into `dir`.
pub fn preprocessed(dir: &Path, header: &str, args: &[String]) -> String {
    let program = dir.join("owned_types_header.c");
    std::fs::write(&program, format!("#include \"{header}\"\n")).expect("the header program");
    let cc = std::env::var("CC").unwrap_or_else(|_| "cc".to_string());
    let out = Command::new(&cc)
        .arg("-E")
        .args(args)
        .arg(&program)
        .output_bounded()
        .unwrap_or_else(|e| panic!("failed to spawn C compiler {cc:?}: {e}"));
    assert!(
        out.status.success(),
        "`{cc} -E` does not read `{header}`:\n{}",
        String::from_utf8_lossy(&out.stderr)
    );
    String::from_utf8_lossy(&out.stdout).into_owned()
}

/// The words and marks of C text, as the preprocessor leaves it.
fn tokens(text: &str) -> Vec<&str> {
    let mut tokens = Vec::new();
    let mut start = None;
    for (at, c) in text.char_indices() {
        let word = c.is_ascii_alphanumeric() || c == '_';
        match (word, start) {
            (true, None) => start = Some(at),
            (false, Some(from)) => {
                tokens.push(&text[from..at]);
                start = None;
            }
            _ => {}
        }
        if !word && !c.is_whitespace() {
            tokens.push(&text[at..at + c.len_utf8()]);
        }
    }
    if let Some(from) = start {
        tokens.push(&text[from..]);
    }
    tokens
}

/// The words that begin a parameter of a type C itself names; its other types end in `_t`.
const C_TYPES: [&str; 10] = [
    "void", "char", "_Bool", "bool", "short", "int", "long", "unsigned", "float", "double",
];

/// The parameters of each function the text declares, by name: the first parenthesised list after
/// the name whose first parameter names a type (a call's first argument is an expression). Each
/// parameter is its tokens.
pub fn declarations(text: &str) -> BTreeMap<String, Vec<Vec<String>>> {
    let tokens = tokens(text);
    let mut declared = BTreeMap::new();
    for (at, &name) in tokens.iter().enumerate() {
        let is_word = name.starts_with(|c: char| c.is_ascii_alphabetic() || c == '_');
        if !is_word || tokens.get(at + 1) != Some(&"(") || declared.contains_key(name) {
            continue;
        }
        let mut params: Vec<Vec<String>> = vec![Vec::new()];
        let mut depth = 0usize;
        for token in &tokens[at + 2..] {
            match *token {
                "(" => depth += 1,
                ")" if depth == 0 => break,
                ")" => depth -= 1,
                "," if depth == 0 => {
                    params.push(Vec::new());
                    continue;
                }
                _ => {}
            }
            params
                .last_mut()
                .expect("one parameter at least")
                .push((*token).to_owned());
        }
        // A call's first argument is an expression, and a parameter is a type and a name, or a
        // type and a pointer.
        let first = &params[0];
        let names_a_type = first
            .iter()
            .find(|token| *token != "const" && *token != "struct")
            .is_some_and(|token| token.ends_with("_t") || C_TYPES.contains(&token.as_str()))
            && (first.len() >= 2 || first[..] == ["void"]);
        if names_a_type {
            declared.insert(name.to_owned(), params);
        }
    }
    declared
}

/// One owned type the header declares a null of: `<prefix>_owned_<name>_t`.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub struct OwnedType {
    /// The family's prefix: `z`, `ze`, `zc`.
    pub prefix: String,
    /// The type's name between `_owned_` and `_t`.
    pub name: String,
}

impl OwnedType {
    /// The owned type's C name.
    pub fn owned(&self) -> String {
        format!("{}_owned_{}_t", self.prefix, self.name)
    }

    fn moved(&self) -> String {
        format!("{}_moved_{}_t", self.prefix, self.name)
    }

    fn door(&self, verb: &str) -> String {
        format!("{}_{}_{verb}", self.prefix, self.name)
    }

    fn internal(&self, verb: &str) -> String {
        format!("{}_internal_{}_{verb}", self.prefix, self.name)
    }
}

/// Every owned type `declared` holds a null of whose one parameter is a pointer to that type.
pub fn owned_types(declared: &BTreeMap<String, Vec<Vec<String>>>) -> Vec<OwnedType> {
    let mut types = Vec::new();
    for (door, params) in declared {
        let Some((prefix, rest)) = door.split_once("_internal_") else {
            continue;
        };
        let Some(name) = rest.strip_suffix("_null") else {
            continue;
        };
        let ty = OwnedType {
            prefix: prefix.to_owned(),
            name: name.to_owned(),
        };
        let param: Vec<&str> = params[0]
            .iter()
            .map(String::as_str)
            .filter(|token| *token != "struct")
            .collect();
        if params.len() == 1
            && param.first() == Some(&ty.owned().as_str())
            && param.get(1) == Some(&"*")
        {
            types.push(ty);
        }
    }
    types
}

/// The C type of a parameter: its tokens without its name, so a typedef'd callback reads as its
/// typedef and one written as a declarator (`void (*call)(...)`) reads as `void (*)(...)`.
fn parameter_type(param: &[String]) -> Option<String> {
    let mut kept: Vec<&str> = param.iter().map(String::as_str).collect();
    if let Some(at) = kept
        .windows(3)
        .position(|w| w[0] == "(" && w[1] == "*" && w[2] != ")")
    {
        kept.remove(at + 2);
    } else if kept.len() >= 2 && !kept.contains(&"(") {
        kept.pop();
    } else {
        return None;
    }
    Some(kept.join(" "))
}

/// Whether `param` is a closure's drop callback: `void (*)(void *)` by any name of it.
fn is_drop_callback(param: &[String]) -> bool {
    let Some(ty) = parameter_type(param) else {
        return false;
    };
    ty == "z_closure_drop_callback_t" || ty.replace(' ', "").starts_with("void(*)(void*")
}

/// The type of the call of the closure `ty` its constructor `<prefix>_closure_<rest>` takes, when
/// the constructor is the shape every closure's is: the closure, its call, its drop and their
/// context.
fn closure_call_type(
    declared: &BTreeMap<String, Vec<Vec<String>>>,
    ty: &OwnedType,
) -> Option<String> {
    if !ty.name.starts_with("closure_") {
        return None;
    }
    let params = declared.get(&format!("{}_{}", ty.prefix, ty.name))?;
    let context: Vec<&str> = params.get(3)?.iter().map(String::as_str).collect();
    if params.len() != 4 || !is_drop_callback(&params[2]) || context.first() != Some(&"void") {
        return None;
    }
    parameter_type(&params[1])
}

/// The probe: a C program including `header` that walks every owned type of `declared`, and the
/// types it walks whole.
pub fn probe(header: &str, declared: &BTreeMap<String, Vec<Vec<String>>>) -> (String, Vec<String>) {
    let types = owned_types(declared);
    let mut c = String::new();
    let _ = write!(
        c,
        "#include <stdio.h>\n#include <string.h>\n#include \"{header}\"\n\n\
         static int drops;\n\
         static void count_drop(void *context) {{\n    drops += context == (void *)&drops ? 1 : 100;\n}}\n\
         static void noop(void) {{}}\n\n\
         int main(void) {{\n    printf(\"types=%d\\n\", {});\n",
        types.len()
    );
    let mut walked = Vec::new();
    for ty in &types {
        let owned = ty.owned();
        let moved = ty.moved();
        let (null, check) = (ty.internal("null"), ty.internal("check"));
        let (take, drop) = (ty.door("take"), ty.door("drop"));
        let missing: Vec<&str> = [(&check, "check"), (&take, "take"), (&drop, "drop")]
            .into_iter()
            .filter(|(door, _)| !declared.contains_key(door.as_str()))
            .map(|(_, verb)| verb)
            .collect();
        if !missing.is_empty() {
            let _ = writeln!(
                c,
                "    printf(\"{owned}: no {}\\n\");",
                missing.join(", no ")
            );
            continue;
        }
        walked.push(owned.clone());
        let _ = write!(
            c,
            "    {{\n\
             \x20       {owned} a;\n\
             \x20       {owned} b;\n\
             \x20       memset(&a, 0xA5, sizeof a);\n\
             \x20       {null}(&a);\n\
             \x20       int null_says = (int){check}(&a);\n\
             \x20       printf(\"{owned}: null check=%d\\n\", null_says);\n\
             \x20       memset(&b, 0xA5, sizeof b);\n\
             \x20       {take}(&b, ({moved} *)&a);\n\
             \x20       int dst_says = (int){check}(&b);\n\
             \x20       int src_says = (int){check}(&a);\n\
             \x20       printf(\"{owned}: moved gravestone check dst=%d src=%d\\n\", dst_says, src_says);\n\
             \x20       {drop}(({moved} *)&a);\n\
             \x20       {drop}(({moved} *)&b);\n\
             \x20       int dropped_says = (int){check}(&b);\n\
             \x20       printf(\"{owned}: dropped gravestone check=%d\\n\", dropped_says);\n\
             \x20   }}\n"
        );
        let Some(call) = closure_call_type(declared, ty) else {
            continue;
        };
        let ctor = format!("{}_{}", ty.prefix, ty.name);
        let _ = write!(
            c,
            "    {{\n\
             \x20       {owned} a;\n\
             \x20       {owned} b;\n\
             \x20       drops = 0;\n\
             \x20       {null}(&a);\n\
             \x20       {ctor}(&a, ({call})(void (*)(void))noop, count_drop, &drops);\n\
             \x20       int made_says = (int){check}(&a);\n\
             \x20       printf(\"{owned}: made check=%d\\n\", made_says);\n\
             \x20       memset(&b, 0xA5, sizeof b);\n\
             \x20       {take}(&b, ({moved} *)&a);\n\
             \x20       int dst_says = (int){check}(&b);\n\
             \x20       int src_says = (int){check}(&a);\n\
             \x20       printf(\"{owned}: moved value check dst=%d src=%d\\n\", dst_says, src_says);\n\
             \x20       {drop}(({moved} *)&a);\n\
             \x20       printf(\"{owned}: drop of the source let go %d\\n\", drops);\n\
             \x20       {drop}(({moved} *)&b);\n\
             \x20       int dropped_says = (int){check}(&b);\n\
             \x20       printf(\"{owned}: drop of the value let go %d check=%d\\n\", drops, dropped_says);\n\
             \x20       {drop}(({moved} *)&b);\n\
             \x20       printf(\"{owned}: a second drop let go %d\\n\", drops);\n\
             \x20       {null}(&a);\n\
             \x20       {ctor}(&a, NULL, count_drop, &drops);\n\
             \x20       int empty_says = (int){check}(&a);\n\
             \x20       printf(\"{owned}: made with no call check=%d\\n\", empty_says);\n\
             \x20       {drop}(({moved} *)&a);\n\
             \x20       printf(\"{owned}: its drop let go %d\\n\", drops);\n\
             \x20   }}\n"
        );
    }
    c.push_str("    printf(\"done\\n\");\n    return 0;\n}\n");
    (c, walked)
}

#[cfg(test)]
mod tests {
    use super::*;

    const HEADER: &str = "typedef struct { void *p; } z_owned_a_t;\n\
        typedef struct { z_owned_a_t _this; } z_moved_a_t;\n\
        void z_internal_a_null(z_owned_a_t *obj);\n\
        _Bool z_internal_a_check(const z_owned_a_t *obj);\n\
        void z_a_take(z_owned_a_t *obj, z_moved_a_t *src);\n\
        void z_a_drop(z_moved_a_t *obj);\n\
        static inline void z_b_take(struct z_owned_b_t *o, z_moved_b_t *s) {\n\
        *o = s->_this; z_internal_b_null(&s->_this); }\n\
        void z_internal_b_null(struct z_owned_b_t *this_);\n\
        void z_internal_closure_c_null(z_owned_closure_c_t *closure);\n\
        _Bool z_internal_closure_c_check(const z_owned_closure_c_t *closure);\n\
        void z_closure_c_take(z_owned_closure_c_t *obj, z_moved_closure_c_t *src);\n\
        void z_closure_c_drop(z_moved_closure_c_t *obj);\n\
        void z_closure_c(struct z_owned_closure_c_t *this_, void (*call)(struct z_loaned_c_t *c, \
        void *context), void (*drop)(void *context), void *context);\n";

    /// A null declaration names an owned type, a call in an inline body does not hide the
    /// declaration that follows it, and a pointer parameter of another type is no owned type's.
    #[test]
    fn the_header_names_its_owned_types_by_their_null() {
        let declared = declarations(HEADER);
        let names: Vec<String> = owned_types(&declared)
            .iter()
            .map(OwnedType::owned)
            .collect();
        assert_eq!(names, ["z_owned_a_t", "z_owned_b_t", "z_owned_closure_c_t"]);
        assert_eq!(declared["z_a_take"].len(), 2);
    }

    /// A function is declared by a first parameter of a type, C's own as any other, and named by no
    /// call. Turned red by a reader that takes the types ending in `_t` alone (`C_TYPES`), or one
    /// that takes every name before a list.
    #[test]
    fn a_function_is_declared_by_a_parameter_of_any_type_and_by_no_call() {
        let declared = declarations(
            "int z_a(const char *start, size_t len); void z_b(_Bool on); void z_c(void);\n\
             static inline int z_d(size_t n) { return z_e(start, n) + z_f(1) + z_g(&n); }\n",
        );
        let names: Vec<&str> = declared.keys().map(String::as_str).collect();
        assert_eq!(names, ["z_a", "z_b", "z_c", "z_d"]);
    }

    /// A type with every door is walked whole, one the header declares no check of is named with
    /// what it lacks, and a closure whose constructor writes its call as a declarator is made
    /// with that declarator, its name taken out.
    #[test]
    fn the_probe_walks_whole_types_and_names_the_rest() {
        let (c, walked) = probe("h.h", &declarations(HEADER));
        assert_eq!(walked, ["z_owned_a_t", "z_owned_closure_c_t"]);
        assert!(c.contains("printf(\"types=%d\\n\", 3);"));
        assert!(c.contains("z_owned_b_t: no check, no drop"));
        assert!(c.contains("z_a_take(&b, (z_moved_a_t *)&a);"));
        assert!(c.contains(
            "z_closure_c(&a, (void ( * ) ( struct z_loaned_c_t * c , void * context ))\
             (void (*)(void))noop, count_drop, &drops);"
        ));
        assert!(
            !c.contains("z_a(&a"),
            "a type that is no closure is not made"
        );
    }
}

#!/usr/bin/env python3
# SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
# SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
"""R2991 (no register item) -- a field of a pico options struct must be READ by
something, or be listed here with the reason nothing reads it.

## The defect this closes, and why it is a class

`wz-capi-pico` mirrors zenoh-pico's `*_options_t` structs field for field so a
C program can stack-allocate one, fill it and pass it. Mirroring the LAYOUT is
a different act from reading the FIELDS, and nothing ties them: a struct can be
declared, sized, offset-pinned, defaulted and exported while the function that
takes it never looks at a field. The program links, runs and delivers, and what
it asked for is not what happens. This crate has paid for that at least five
times, each time found by reading one struct:

  * `z_put_options_t` took a `void *` and ignored every field (R311y559);
  * `z_get_options_t`'s QoS trio was carried and dropped (R311y551);
  * the reply options' encoding, timestamp and source info (R311y562);
  * `z_declare_publisher`'s options, five fields, with the advanced publisher's
    embedded copy of them (R2991);
  * and, found in R2991 by the audit this gate makes permanent, a querier's
    encoding, a detection key's metadata and a reply's express flag.

Each of those was a SENTENCE in a reason ("options are ignored", "a named gap")
that was true when written and was not struck when the round that fixed it
landed, and each was found by a person reading a struct. A class that leaks
more than twice gets a gate.

## What it measures

POPULATION, derived from the source and never listed: every `pub struct
<name>_options_t` under `crates/wz-capi-pico/src`, and each named field of it.
A field is READ when some function with a parameter of that struct's type reads
it off THAT PARAMETER in its body -- `(*options).field` or `options.field`, the
parameter's own name, which a `let options = &*options;` re-binds harmlessly --
or, for a struct EMBEDDED in the parameter's type, through the embedding field's
name (`(*options).publisher_options.priority`, which is how
`ze_advanced_publisher_options_t` carries a `z_publisher_options_t`). A function
named `*_default` (which only writes) does not count, and neither does an
assignment.

The receiver matters: the first cut of this gate matched `.priority` anywhere in
a function that took the struct, and the control that deleted the publisher's
priority read stayed GREEN, because `ze_advanced_publisher_options_t`'s function
also reads `.cache.priority`. The four fields that matter most to a publisher
(encoding, congestion control, priority, express) are also fields of the cache,
the reply and the querier options, so the name collision was the ordinary case.

Two reads name no field of the parameter, and are read as what they are:

  * a VIEW of the struct's tail as another options struct,
    `addr_of!(options.f).cast::<other_options_t>()`, which a door hands to the one
    body that reads both structs (`z_query_reply` hands its tail to the Del's
    body). Taking the address reads nothing, so `f` is not read by it; each field
    of the struct from `f` on that `other_options_t` has by name is read when
    that field of `other_options_t` is. The gate does not check that the two
    tails are laid out alike: the source asserts that beside the structs;
  * `read_in(options)` (`sized_in.rs`), which reads the first word of a struct
    the program sized, its `struct_size`, before it copies the rest: a struct
    with a `struct_size` field handed to it has that field read.

The COPY `read_in` makes is the struct as the program wrote it, so a field read off
it is a read of the parameter: a local whose `let` initialiser hands the parameter
to `read_in`, and the `Ok(x)` / `Some(x)` arm of a `match` or an `if let` on such a
call or on such a local, are receivers of the parameter's struct
(`let read = match read_in(ext) { Ok(read) => read, .. }; read.links`).

A struct read through a FACTS TABLE is read where the table names its fields: a
`static` whose type is a `*Facts` table (`static GET_SHAPE: ShapeFacts = ShapeFacts {
.. }`) holds the offset of each field one body reads where it lies, written
`field_at!(z_get_options_t, target: z_query_target_t)` or `offset_of!(T, f)`, and
each field so named in the static's initializer is read. A `const` of a `*Facts` type that the
static's initializer names (`levels: Some(PUT_LEVELS)`) is part of the table, its fields read as
the static's own, and so is a const that one names; a const no such static reaches reads nothing.
A door's row (`static QUERIER: DeclareRow = ..`) holds its kind's facts and is such a static: the
declare door reads the program's options by the facts the row names.
A default's row
(`const PUT_DEFAULTS: Defaults = defaults!(..)`, `crate::option_defaults`) is no facts table: it
names the fields a default WRITES, and reads nothing. An `offset_of!` anywhere else, a
layout pin's `const _: () = assert!(..)` among them, reads nothing.

A struct read through a TRAIT is read where the trait's methods are called on it:

  * a method of a trait impl for the struct (`impl WriteOptions for put_options_t`)
    reads what it reads off `self`, as an inherent method does, when it is called
    on the parameter;
  * a door that hands the parameter to a GENERIC function (`WriteStatements::of(ext)`
    with `of<T: WriteOptions>(at: *const T)`) has read what that function reads of
    its value: each method of a trait bounding the type parameter (inline or in a
    `where` clause) that the function calls on the value or on a copy `read_in`
    made of it, resolved on THIS struct's impl of THAT trait, and `struct_size`
    when the function hands the value to `read_in`. A generic function that hands
    the value on to another generic function reads what that one reads, to a
    fixpoint. A method of the struct's impl of a trait no bound names, or one the
    generic function never calls, reads nothing; neither does a generic function
    the door does not hand the parameter to.

A struct read in a FORM is read where one body, which names no type parameter, reads the
bytes of it: the struct's impl of a trait names the form (`const FORM: WriteForm =
WriteForm::Delete`), the generic function a door hands the parameter to hands on its bytes
with that constant (`of_form(at.cast::<u8>(), T::FORM)`), and the body's arm of that form
(`WriteForm::Delete => { .. }`) shows the bytes as a struct, by a `cast` to it or as the
`assume_init_ref()` of a `MaybeUninit` of it, and reads that. Each field the arm reads off
the struct it shows, or off `self` in a method it calls there, is read of every struct of the
form that has it by name, and `struct_size` where the body hands the bytes to `judge_size`.
Where the struct shown is another than the door's, only the fields the source holds to lie
alike are read through it: those a `lies_as_*!(door's struct: field, ..)` names, whose
assertions the compiler runs; a field left out of that list is unread here.

A struct read through a MACRO is read where the macro's transcriber reads the fragment it is
handed in: an arm whose matcher is fragments alone (`($query:expr, $options:expr)`) gives each a
position, and a call `state_query!(&mut query, options)` with the struct (or a reference to it) in
a position reads each field the transcriber reads off that fragment, or off a local bound to it
(`let options = $options;`), and what each method it calls there reads of the struct.

Three bindings carry the struct as a parameter does: a local a pointer is cast to it in
(`let options = options.cast::<z_querier_options_t>();`), over the rest of its body; the
`Some(x)` of a local holding a receiver's `as_ref()` (`let o = unsafe { o.as_ref() }; match o`),
as of the `as_ref()` itself, an `unsafe` block around it or not, and with either the parameter of
a closure a method of the `Option` hands the value to (`options.as_ref().map(|o| o.what)`), over the
closure's own body; and a name a pattern of an enum's
variant binds to a field whose type is the struct (`GetFrom::Session { options, .. } => ..`), over
the arm or the `if let` block. The variant built as a value binds nothing.

A struct read through a HEAD is read where a body that copies its bytes into another struct reads
that one: a door hands `ext.cast()` to a body that holds a `MaybeUninit::<Head>`, hands the
parameter and `head.as_mut_ptr()` to one call (the copy), and reads fields off the head or its
`assume_init()`. Each field the head reads is read of the door's struct when the two, each
`#[repr(C)]`, lay it alike: the prefix they share by name and by type, in order, which a C layout
lays at the same offsets. `struct_size` is read where that body hands the parameter to
`judge_size`.

## The one writer of a default

A door named `*_options_default` writes its struct's defaults, and a default written by
hand is where a door's default and the read of the same struct part: a field written at
another offset, a level forgotten in one door of a family and written in the next. So
every such door hands its struct to the one writer (`write_defaults`,
`crates/wz-capi-pico/src/option_defaults.rs`) with its row, and does nothing else to it:
its body calls `write_defaults(..)` as a function (not a method of the same name), and
holds no assignment, no raw write (`write`, `write_bytes`, `copy_nonoverlapping`, ...,
`as_mut()`) and no call of another `*_default` door that would fill a part of it. A
null check and the result a pico door answers (`return Z_ERR_NULL`, `Z_OK`) are no
write. The crate defines `fn write_defaults` once: a second one is a second writer.

An UNREAD field must be in `UNREAD_WITH_REASON`, each with the reason nothing
reads it. The table is checked in BOTH directions: an unread field that is not
listed fails, and a listed field that has become read fails too, so the reason
cannot outlive the gap it explained.

## What it does NOT measure, stated rather than implied

It finds fields NO function reads off the parameter. It cannot say a read is the
RIGHT read: a field read and then dropped satisfies it, and so does one read
into the wrong slot. That half is the wire legs' and the round trips'. It is
also text-based: a read through a destructuring pattern (`Struct { field, .. } =
*options`), or through a local alias of the parameter other than a reference to
it, its `as_ref()` and a `read_in` copy, is invisible to it. A generic function
is named by its last path segment, and functions of one name are joined: two
generic `of`s each read what either reads. A call through a trait path
(`WriteOptions::members(&read)`) is not followed, nor is a trait's default
method body, nor a generic function's own nested call through a closure. A real
read it misses shows up as a FALSE unread, which fails loudly, and the fix is to
write the read as a field access of the parameter. The blind spot that matters
runs the other way (a wrong read passes), and it is the first one.

## Population zero is a FAIL

Below `MIN_STRUCTS` structs or `MIN_FUNCTIONS` parsed functions the gate fails
rather than report green over a source it could not read; the number it prints
is the signal, not the exit status. `--selftest` drives the analysis over
fixtures, each axis on its own.

## Exit codes

  0  every options field is read or listed, and every options default door hands its
     struct to the one writer
  1  a field is unread and unlisted, or a listed field is read or absent, or an options
     default door writes by hand, or the crate has not exactly one writer
  2  the source could not be read, or the population is below its floor
"""
import os
import pathlib
import re
import sys

sys.path.insert(0, str(pathlib.Path(__file__).resolve().parent))
import upstream_release_distance as urd  # noqa: E402  the live pins; the deriver the pin gates share

#: What `--check` reads of the tree (changed_gate_selftests.py).
ARM_READS = {"--check": ("crates/wz-capi-pico/src/**", "vendor/zenoh-pico", ".gitmodules")}

ROOT = os.path.dirname(os.path.dirname(os.path.dirname(os.path.abspath(__file__))))
SRC_DIR = os.path.join(ROOT, "crates", "wz-capi-pico", "src")

# The zenoh-pico release the reasons in UNREAD_WITH_REASON were read against, and the
# submodule they are bound to. A reason such as "a no-op in pico X" is a claim about ONE
# release. It is a tripwire, not a copy: moving the pico pin must force a human to re-read
# each reason, so `check()` refuses until REASONS_READ_AT moves with them. The pin is read
# from the tree's own pins, which needs no provisioned checkout.
PICO_REPO = "https://github.com/eclipse-zenoh/zenoh-pico"
REASONS_READ_AT = "1.10.2"

# The floors. A parse that finds fewer has stopped reading the crate.
MIN_STRUCTS = 25
MIN_FUNCTIONS = 400
MIN_DEFAULT_DOORS = 50

# Every unread field and WHY nothing reads it. Checked both ways.
UNREAD_WITH_REASON = {
    "z_open_options_t.auto_start_lease_task": (
        "pico's z_open never reads it either (api.c z_open reads only auto_start_read_task "
        "and auto_start_admin_space); its DEFAULT is compared by the options-default leg"
    ),
    "z_open_options_t.executor_task_attributes": (
        "thread attributes of pico's executor thread; wz's drive thread takes none"
    ),
    "zp_task_read_options_t.task_attributes": (
        "thread attributes of pico's read task; wz has no such thread to apply them to"
    ),
    "zp_task_lease_options_t.task_attributes": (
        f"thread attributes of pico's lease task, itself a no-op in pico {REASONS_READ_AT}"
    ),
    "z_query_reply_options_t.congestion_control": (
        "documented ignored by pico itself: a reply's congestion control is the query's"
    ),
    "z_query_reply_options_t.priority": (
        "documented ignored by pico itself: a reply's priority is the query's"
    ),
    "z_query_reply_del_options_t.congestion_control": (
        "documented ignored by pico itself: a reply's congestion control is the query's"
    ),
    "z_query_reply_del_options_t.priority": (
        "documented ignored by pico itself: a reply's priority is the query's"
    ),
    "ze_advanced_publisher_delete_options_t.timestamp": (
        "pico overwrites it with the publisher's own sequencing before it sends "
        "(ze_advanced_publisher_delete sets opt.delete_options.timestamp)"
    ),
    "ze_advanced_publisher_delete_options_t.source_info": (
        "pico overwrites it with the publisher's own sequencing before it sends "
        "(ze_advanced_publisher_delete sets opt.delete_options.source_info)"
    ),
    "ze_advanced_subscriber_options_t.subscriber_options": (
        "z_subscriber_options_t is a one-byte dummy in this configuration "
        "(Z_FEATURE_LOCAL_SUBSCRIBER is 0), so there is nothing in it to read"
    ),
}


def strip_code(text):
    """`text` with comments removed and string and char literals blanked, so a
    field name in a comment or a message is not read as code."""
    out = []
    i, n = 0, len(text)
    while i < n:
        c = text[i]
        two = text[i:i + 2]
        if two == "//":
            while i < n and text[i] != "\n":
                i += 1
        elif two == "/*":
            depth = 1
            i += 2
            while i < n and depth:
                if text[i:i + 2] == "/*":
                    depth += 1
                    i += 2
                elif text[i:i + 2] == "*/":
                    depth -= 1
                    i += 2
                else:
                    i += 1
        elif (
            c == "r"
            and re.match(r'r#*"', text[i:i + 8])
            and (i == 0 or not (text[i - 1].isalnum() or text[i - 1] == "_"))
        ):
            m = re.match(r'r(#*)"', text[i:])
            closer = '"' + m.group(1)
            j = text.find(closer, i + len(m.group(0)))
            i = n if j < 0 else j + len(closer)
            out.append('""')
        elif c == '"':
            i += 1
            while i < n and text[i] != '"':
                i += 2 if text[i] == "\\" else 1
            i += 1
            out.append('""')
        elif c == "'":
            m = re.match(r"'(?:\\.[^']*|[^'\\])'", text[i:])
            if m:
                out.append("' '")
                i += len(m.group(0))
            else:
                out.append(c)
                i += 1
        else:
            out.append(c)
            i += 1
    return "".join(out)


def balanced(text, start, open_ch, close_ch):
    """Index just past the `close_ch` matching the `open_ch` at `start`."""
    depth = 0
    i = start
    while i < len(text):
        if text[i] == open_ch:
            depth += 1
        elif text[i] == close_ch:
            depth -= 1
            if depth == 0:
                return i + 1
        i += 1
    return len(text)


STRUCT_RE = re.compile(r"\bpub\s+struct\s+(\w+_options_t)\s*\{")
FN_RE = re.compile(r"\bfn\s+(\w+)\s*")


def parse_structs(code):
    """`{struct: [(field, type text)]}` for every `pub struct *_options_t`."""
    structs = {}
    for m in STRUCT_RE.finditer(code):
        body_end = balanced(code, m.end() - 1, "{", "}")
        body = code[m.end():body_end - 1]
        depth = 0
        start = 0
        pieces = []
        for i, ch in enumerate(body):
            if ch in "<([{":
                depth += 1
            elif ch == ">" and i > 0 and body[i - 1] == "-":
                continue  # the arrow of a fn-pointer type closes nothing
            elif ch in ">)]}":
                depth -= 1
            elif ch == "," and depth == 0:
                pieces.append(body[start:i])
                start = i + 1
        pieces.append(body[start:])
        fields = []
        for piece in pieces:
            # R3416 -- a field's outer attributes are not its name. The header arms gate
            # fields with `#[cfg(feature = "...")]`, and a piece that began with one matched
            # nothing, so `z_open_options_t` lost its task fields and its admin-space flag.
            piece = piece.lstrip()
            while piece.startswith("#["):
                piece = piece[balanced(piece, 1, "[", "]"):].lstrip()
            fm = re.match(r"\s*(?:pub(?:\([^)]*\))?\s+)?(\w+)\s*:\s*(.+)", piece, re.S)
            if fm:
                fields.append((fm.group(1), fm.group(2)))
        structs[m.group(1)] = fields
    return structs


def parse_functions(code):
    """`[(name, params text, body text)]` for every `fn` with a body."""
    fns = []
    for m in FN_RE.finditer(code):
        i = m.end()
        if i < len(code) and code[i] == "<":
            i = balanced(code, i, "<", ">")
            while i < len(code) and code[i].isspace():
                i += 1
        if i >= len(code) or code[i] != "(":
            continue
        params_end = balanced(code, i, "(", ")")
        params = code[i + 1:params_end - 1]
        j = params_end
        while j < len(code) and code[j] not in "{;":
            j += 1
        if j >= len(code) or code[j] != "{":
            continue
        body_end = balanced(code, j, "{", "}")
        fns.append((m.group(1), params, code[j + 1:body_end - 1]))
    return fns


IMPL_RE = re.compile(r"\bimpl\s+(?:(?:\w+\s*::\s*)*(\w+)\s+for\s+)?(?:\w+\s*::\s*)*(\w+_options_t)\s*\{")
SELF_PARAM_RE = re.compile(r"\s*&?\s*(?:mut\s+)?self\b")


def parse_methods(code, structs):
    """(`{struct: {method: {field}}}`, `{(trait, struct): {method: {field}}}`): for each
    method of an options struct that takes `self`, inherent or of a trait impl, the
    struct's fields it reads off `self`; the second map keeps a trait impl's methods
    apart by trait, which a generic function bounded by that trait reaches.

    R3416 -- a field that exists in one header arm only is read through a method
    spelled twice under complementary `cfg`s (`take_cancellation_token` reads
    `self.cancellation_token` where the field exists and answers `None` where it
    does not), so the caller names no field and compiles in both arms. A method
    spelled twice reads the union of what its spellings read."""
    methods = {}
    by_trait = {}
    for m in IMPL_RE.finditer(code):
        trait, struct = m.group(1), m.group(2)
        if struct not in structs:
            continue
        body_end = balanced(code, m.end() - 1, "{", "}")
        names = [f for f, _ in structs[struct]]
        for fname, params, body in parse_functions(code[m.end():body_end - 1]):
            if not SELF_PARAM_RE.match(params):
                continue
            fields = {
                fld for fld in names
                if re.search(r"\bself\s*\.\s*" + re.escape(fld) + r"\b(?!\s*=[^=])", body)
            }
            methods.setdefault(struct, {}).setdefault(fname, set()).update(fields)
            if trait:
                by_trait.setdefault((trait, struct), {}).setdefault(fname, set()).update(fields)
    return methods, by_trait


def split_params(params):
    """`[(name, type text)]` of a parameter list, split at top-level commas.
    A receiver (`self`) and a pattern that binds no single name are skipped."""
    out = []
    depth = 0
    start = 0
    pieces = []
    for i, ch in enumerate(params):
        if ch in "<([{":
            depth += 1
        elif ch == ">" and i > 0 and params[i - 1] == "-":
            continue
        elif ch in ">)]}":
            depth -= 1
        elif ch == "," and depth == 0:
            pieces.append(params[start:i])
            start = i + 1
    pieces.append(params[start:])
    for piece in pieces:
        m = re.match(r"\s*(?:mut\s+)?(\w+)\s*:\s*(.+)", piece, re.S)
        if m:
            out.append((m.group(1), m.group(2)))
    return out


def split_top(text, angles):
    """Pieces of `text` split at its top-level commas; `angles` counts `<>` as brackets,
    which a type needs and an expression (where `<` compares) must not."""
    opens, closes = ("<([{", ">)]}") if angles else ("([{", ")]}")
    depth = 0
    start = 0
    pieces = []
    for i, ch in enumerate(text):
        if ch in opens:
            depth += 1
        elif ch == ">" and i > 0 and text[i - 1] == "-":
            continue
        elif ch in closes:
            depth -= 1
        elif ch == "," and depth == 0:
            pieces.append(text[start:i])
            start = i + 1
    pieces.append(text[start:])
    return pieces


def statement_end(text, i):
    """Index of the `;` that ends the statement running at `i` (or of the bracket that
    closes the block it is in)."""
    depth = 0
    while i < len(text):
        ch = text[i]
        if ch in "([{":
            depth += 1
        elif ch in ")]}":
            if depth == 0:
                return i
            depth -= 1
        elif ch == ";" and depth == 0:
            return i
        i += 1
    return i


def head_and_block(text, start):
    """(head, block) of a `match` or `if let` whose keyword ends at `start`: the
    expression up to the first top-level `{` that is not an `unsafe` block's, and that
    block's inside."""
    i = start
    depth = 0
    while i < len(text):
        ch = text[i]
        if ch in "([":
            depth += 1
        elif ch in ")]":
            depth -= 1
        elif ch == "{":
            if depth == 0 and not re.search(r"\bunsafe\s*$", text[start:i]):
                end = balanced(text, i, "{", "}")
                return text[start:i], text[i + 1:end - 1]
            i = balanced(text, i, "{", "}")
            continue
        i += 1
    return text[start:], ""


def top_level(block):
    """`block` with the inside of every block nested in it blanked: the arms of a
    `match` without the arms of the matches in them."""
    out = []
    depth = 0
    for ch in block:
        if ch == "{":
            depth += 1
        elif ch == "}":
            depth -= 1
        elif depth:
            ch = " "
        out.append(ch)
    return "".join(out)


ARM_BINDING_RE = re.compile(r"\b(?:Ok|Some)\s*\(\s*(?:ref\s+)?(?:mut\s+)?(\w+)\s*\)\s*(?:if\b|=>)")


def read_in_of(rx):
    """The regex of `read_in` handed the receiver `rx`."""
    return r"\bread_in\s*(?:::\s*<[^<>]*>\s*)?\(\s*" + rx + r"\s*\)"


def as_ref_names(body, rx):
    """Names `body` binds to the `Some(x)` of `rx.as_ref()`, in a `match` or an `if let`."""
    names = set(re.findall(
        r"\bmatch\s+(?:unsafe\s*\{\s*)?" + rx + r"\s*\.\s*as_(?:ref|mut)\s*\(\s*\)\s*\}?\s*\{\s*Some\s*\(\s*(\w+)\s*\)",
        body
    ))
    names.update(re.findall(
        r"\bif\s+let\s+Some\s*\(\s*(\w+)\s*\)\s*=\s*(?:unsafe\s*\{\s*)?" + rx
        + r"\s*\.\s*as_(?:ref|mut)\s*\(\s*\)",
        body
    ))
    return names


AS_REF = r"\s*\.\s*as_(?:ref|mut)\s*\(\s*\)\s*\}?"
# The methods of an `Option` whose last argument is a closure of the value it holds.
OF_VALUE = r"\s*\.\s*(?:map|map_or|map_or_else|and_then|is_some_and|is_none_or|inspect)\s*\("
CLOSURE_RE = re.compile(r"\s*(?:move\s+)?\|\s*(\w+)\s*(?::[^|]*)?\|(.*)", re.S)


def closures_of(body, rx):
    """[(name, scope)] of each closure `body` hands the value `rx.as_ref()` holds, by a method of
    the `Option` or of a local holding it: the closure's parameter, and the closure's own body, the
    only text the name is that value in."""
    held = [rx + AS_REF]
    for local in re.findall(
        r"\blet\s+(?:mut\s+)?(\w+)\s*(?::[^=;]+)?=\s*(?:unsafe\s*\{\s*)?" + rx + AS_REF + r"\s*;", body
    ):
        held.append(r"\b" + re.escape(local) + r"\b")
    found = []
    for value in held:
        for m in re.finditer(value + OF_VALUE, body):
            args = split_top(body[m.end():balanced(body, m.end() - 1, "(", ")") - 1], angles=False)
            args = [arg for arg in args if arg.strip()]
            closure = CLOSURE_RE.fullmatch(args[-1]) if args else None
            if closure:
                found.append((closure.group(1), closure.group(2)))
    return found


def copy_names(body, rx):
    """Names `body` binds to a COPY of the struct at receiver `rx` that `read_in` made
    (`sized_in.rs`), or to the result holding it: a `let` whose initialiser hands `rx` to
    `read_in`, and the `Ok(x)` / `Some(x)` arm of a `match` or an `if let` on such a call or
    on `rx` itself (`&rx` too). A copy holds the program's fields, so a field read off it is
    a read of the struct."""
    read = read_in_of(rx)
    whole = r"\s*(?:&\s*(?:mut\s+)?)?(?:" + rx + r")\s*"

    def derives(expr):
        return re.search(read, expr) or re.fullmatch(whole, expr)

    names = set()
    for m in re.finditer(r"\blet\s+(?:mut\s+)?(\w+)\s*(?::[^=;]+)?=(?!=)", body):
        if re.search(read, body[m.end():statement_end(body, m.end())]):
            names.add(m.group(1))
    for m in re.finditer(r"\bmatch\b", body):
        head, block = head_and_block(body, m.end())
        if derives(head):
            names.update(ARM_BINDING_RE.findall(top_level(block)))
    for m in re.finditer(r"\bif\s+let\s+(?:Ok|Some)\s*\(\s*(?:mut\s+)?(\w+)\s*\)\s*=", body):
        head, _ = head_and_block(body, m.end())
        if derives(head):
            names.add(m.group(1))
    return names


def trait_names(bound):
    """The traits a bound names, each by its last path segment; `?Sized` and a lifetime
    name none."""
    names = set()
    for part in bound.split("+"):
        part = part.strip()
        if not part or part[0] in "?'":
            continue
        m = re.match(r"(?:\w+\s*::\s*)*(\w+)", part)
        if m:
            names.add(m.group(1))
    return names


def parse_generics(code):
    """`[(name, {type parameter: {trait}}, params text, body text)]` for every `fn` with
    type parameters and a body, the bounds read inline and from a `where` clause."""
    out = []
    for m in FN_RE.finditer(code):
        i = m.end()
        if i >= len(code) or code[i] != "<":
            continue
        g_end = balanced(code, i, "<", ">")
        generics = code[i + 1:g_end - 1]
        j = g_end
        while j < len(code) and code[j].isspace():
            j += 1
        if j >= len(code) or code[j] != "(":
            continue
        p_end = balanced(code, j, "(", ")")
        k = p_end
        while k < len(code) and code[k] not in "{;":
            k += 1
        if k >= len(code) or code[k] != "{":
            continue
        bounds = {}
        for piece in split_top(generics, angles=True):
            bm = re.match(r"\s*(?:const\s+)?(\w+)\s*(?::(.*))?$", piece, re.S)
            if bm and not piece.strip().startswith("'"):
                bounds.setdefault(bm.group(1), set()).update(trait_names(bm.group(2) or ""))
        wm = re.search(r"\bwhere\b(.*)$", code[p_end:k], re.S)
        if wm:
            for piece in split_top(wm.group(1), angles=True):
                bm = re.match(r"\s*(\w+)\s*:(.*)$", piece, re.S)
                if bm and bm.group(1) in bounds:
                    bounds[bm.group(1)].update(trait_names(bm.group(2)))
        body_end = balanced(code, k, "{", "}")
        out.append((m.group(1), bounds, code[j + 1:p_end - 1], code[k + 1:body_end - 1]))
    return out


def positional_params(params):
    """`[(position, name or None, type text)]` of a parameter list without its receiver
    (`self`), the position a call's argument list gives it."""
    out = []
    pieces = [p for p in split_top(params, angles=True) if p.strip()]
    pieces = [p for p in pieces if not re.match(r"\s*&?\s*(?:'\w+\s+)?(?:mut\s+)?self\b", p)]
    for pos, piece in enumerate(pieces):
        m = re.match(r"\s*(?:mut\s+)?(\w+)\s*:(.+)", piece, re.S)
        out.append((pos, m.group(1) if m else None, m.group(2) if m else piece))
    return out


def param_rx(pname):
    """The receiver regex of parameter `pname`: itself or what it points at."""
    return (
        r"(?:\(\s*\*\s*" + re.escape(pname) + r"\s*\)|\*\s*" + re.escape(pname) + r"\b|\b"
        + re.escape(pname) + r")"
    )


def value_receivers(body, pname):
    """The receivers in `body` of the value parameter `pname` holds: itself, a local bound
    to a reference to it, the `Some(x)` of its `as_ref()` and a copy `read_in` made of it
    (`copy_names`), to a fixpoint."""
    found = [param_rx(pname)]
    names = set()
    for _ in range(8):
        grew = False
        for rx in list(found):
            new = set(re.findall(
                r"\blet\s+(?:mut\s+)?(\w+)\s*(?::[^=;]+)?=\s*&\s*(?:mut\s+)?" + rx + r"\s*;", body
            ))
            new |= as_ref_names(body, rx) | copy_names(body, rx)
            for name in sorted(new - names):
                names.add(name)
                found.append(r"\b" + re.escape(name) + r"\b")
                grew = True
        if not grew:
            break
    return found


CALL_RE = re.compile(r"\b(\w+)\s*(?:::\s*<[^<>;{}]*>\s*)?\(")


def handed_to(body, rxs):
    """`{(callee, position)}`: each call in `body` an argument of which is one of the
    receivers `rxs` (or a reference to it), the callee by its last path segment."""
    out = set()
    for m in CALL_RE.finditer(body):
        end = balanced(body, m.end() - 1, "(", ")")
        for pos, arg in enumerate(split_top(body[m.end():end - 1], angles=False)):
            if any(re.fullmatch(r"\s*(?:&\s*(?:mut\s+)?)?(?:" + rx + r")\s*", arg) for rx in rxs):
                out.add((m.group(1), pos))
    return out


def generic_reads(code):
    """`{(fn name, position): (traits' methods, sized)}` for each parameter of a generic
    function whose type names one of its type parameters: the `(trait, method)` pairs it
    calls on that value (a method of a trait bounding the type parameter), and whether it
    hands the value to `read_in`, each closed over the generic functions it hands the value
    on to, to a fixpoint. Functions of one name are joined."""
    own = {}
    for fname, bounds, params, body in parse_generics(code):
        for pos, pname, ptype in positional_params(params):
            tparams = [t for t in bounds if re.search(r"\b" + re.escape(t) + r"\b", ptype)]
            if pname is None or not tparams:
                continue
            traits = set().union(*(bounds[t] for t in tparams))
            rxs = value_receivers(body, pname)
            called = set()
            for rx in rxs:
                called.update(re.findall(rx + r"\s*\.\s*(\w+)\s*\(", body))
            sized = any(re.search(read_in_of(rx), body) for rx in rxs)
            pairs, was_sized, onward = own.setdefault((fname, pos), (set(), [False], set()))
            pairs.update((t, meth) for t in traits for meth in called)
            was_sized[0] = was_sized[0] or sized
            onward.update(handed_to(body, rxs))
    closed = {key: (set(pairs), sized[0]) for key, (pairs, sized, _) in own.items()}
    grew = True
    while grew:
        grew = False
        for key, (_, _, onward) in own.items():
            pairs, sized = closed[key]
            for callee in onward:
                if callee not in closed or callee == key:
                    continue
                more, more_sized = closed[callee]
                if not more <= pairs or (more_sized and not sized):
                    pairs |= more
                    sized = sized or more_sized
                    closed[key] = (pairs, sized)
                    grew = True
    return closed


# The form a trait impl names for its struct, and the fields a struct is held to lie alike in.
FORM_CONST_RE = re.compile(r"\bconst\s+(\w+)\s*:\s*(\w+)\s*=\s*\2\s*::\s*(\w+)\s*;")
LIES_AS_RE = re.compile(r"\blies_as_\w+\s*!\s*\(\s*(\w+_options_t)\s*:")
HELD_RE = re.compile(
    r"\blet\s+(?:mut\s+)?(\w+)\s*=\s*(?:\w+\s*::\s*)*MaybeUninit\s*::\s*<\s*(?:\w+\s*::\s*)*(\w+)\s*>"
)
SHOWN_RE = re.compile(r"\bcast\s*::\s*<\s*(?:\w+\s*::\s*)*(\w+_options_t)\s*>")


def fields_off(body, name, struct, structs, methods):
    """The fields of `struct` that `body` reads off the local `name`, itself or in a method of
    the struct it calls on it."""
    found = {
        fld for fld, _ in structs[struct]
        if re.search(r"\b" + name + r"\s*\.\s*" + re.escape(fld) + r"\b(?!\s*=[^=])(?!\s*\()", body)
    }
    for method, fields in methods.get(struct, {}).items():
        if re.search(r"\b" + name + r"\s*\.\s*" + re.escape(method) + r"\s*\(", body):
            found |= fields
    return found


def form_reads(code, structs, methods):
    """`{(fn name, position): {struct: {field}}}` for each parameter of a generic function
    whose bytes it hands, with the form its struct's impl names, to the one body that reads
    every form: what that body reads of each struct that names a form. Bodies of one name are
    joined."""
    forms = {}
    for m in IMPL_RE.finditer(code):
        trait, struct = m.group(1), m.group(2)
        if trait and struct in structs:
            impl = code[m.end():balanced(code, m.end() - 1, "{", "}") - 1]
            for const, enum, variant in FORM_CONST_RE.findall(impl):
                forms.setdefault((trait, const), []).append((struct, enum, variant))
    alike = {}
    for m in LIES_AS_RE.finditer(code):
        named = code[m.end():statement_end(code, m.end())]
        named = re.sub(r"#\s*\[[^\]]*\]", " ", named)
        alike.setdefault(m.group(1), set()).update(re.findall(r"\w+", named))
    bodies = {}
    for fname, params, body in parse_functions(code):
        bodies.setdefault(fname, []).append((params, body))

    def read_in_form(struct, enum, variant, params, body):
        bytes_at = next((p for _, p, _ in positional_params(params) if p), None)
        found = set()
        if bytes_at and re.search(r"\bjudge_size\s*\(\s*" + bytes_at + r"\b", body):
            found.add("struct_size")
        held = dict(HELD_RE.findall(body))
        arm_rx = r"\b" + enum + r"\s*::\s*" + variant + r"\s*=>\s*\{"
        for arm in re.finditer(arm_rx, body):
            block = body[arm.end():balanced(body, arm.end() - 1, "{", "}") - 1]
            for m in re.finditer(r"\blet\s+(\w+)\s*=(?!=)", block):
                init = block[m.end():statement_end(block, m.end())]
                cast = SHOWN_RE.search(init)
                whole = re.search(r"\b(\w+)\s*\.\s*assume_init_ref\s*\(", init)
                shown = cast.group(1) if cast else held.get(whole.group(1)) if whole else None
                if shown not in structs:
                    continue
                read = fields_off(block, m.group(1), shown, structs, methods)
                found |= read if shown == struct else read & alike.get(struct, set())
        return found & {fld for fld, _ in structs[struct]}

    out = {}
    for fname, bounds, params, body in parse_generics(code):
        for pos, pname, ptype in positional_params(params):
            for tparam, traits in bounds.items():
                if pname is None or not re.search(r"\b" + re.escape(tparam) + r"\b", ptype):
                    continue
                handed = (
                    r"\b(\w+)\s*\(\s*" + re.escape(pname) + r"\s*\.\s*cast\s*::\s*<\s*u8\s*>\s*\(\s*\)"
                    r"\s*,\s*" + re.escape(tparam) + r"\s*::\s*(\w+)\s*\)"
                )
                for callee, const in re.findall(handed, body):
                    for trait in traits:
                        for struct, enum, variant in forms.get((trait, const), []):
                            fields = out.setdefault((fname, pos), {}).setdefault(struct, set())
                            for b_params, b_body in bodies.get(callee, []):
                                fields |= read_in_form(struct, enum, variant, b_params, b_body)
    return out


# A `static` of a facts table or of a door's row, which holds its kind's facts, up to its `=`, and
# a field one names by its offset.
FACTS_STATIC_RE = re.compile(r"\bstatic\s+\w+\s*:\s*(?:\w+\s*::\s*)*(?:\w*Facts|DeclareRow)\s*=")
# A `const` of a facts type, the part of a table a static names.
FACTS_CONST_RE = re.compile(r"\bconst\s+(\w+)\s*:\s*(?:\w+\s*::\s*)*\w*Facts\s*=")
FACTS_FIELD_RE = re.compile(
    r"\b(?:field_at|offset_of)\s*!\s*\(\s*(?:\w+\s*::\s*)*(\w+_options_t)\s*,\s*(\w+)"
)


def facts_tables(code):
    """The initializer of each `*Facts` static in `code`, and of each `*Facts` const one names, by
    name or through a const it names. Consts of one name are joined."""
    consts = {}
    for m in FACTS_CONST_RE.finditer(code):
        consts.setdefault(m.group(1), []).append(code[m.end():statement_end(code, m.end())])
    out = [code[m.end():statement_end(code, m.end())] for m in FACTS_STATIC_RE.finditer(code)]
    reached = set()
    for text in out:
        for name in re.findall(r"\w+", text):
            if name in consts and name not in reached:
                reached.add(name)
                out.extend(consts[name])
    return out


# A macro by example, an enum and a struct of any name, each up to the brace that opens its body.
MACRO_RE = re.compile(r"\bmacro_rules\s*!\s*(\w+)\s*\{")
ENUM_RE = re.compile(r"\benum\s+(\w+)\s*(?:<[^{}]*>)?\s*\{")
BRACKETS = {"(": ")", "[": "]", "{": "}"}
# A macro invoked by its last path segment, with its arguments in parentheses.
MACRO_CALL_RE = re.compile(r"(?<![\w$])(?:\w+\s*::\s*)*(\w+)\s*!\s*\(")


def struct_fields(body):
    """`[(field, type text)]` of a struct's body, each field without its outer attributes."""
    fields = []
    for piece in split_top(body, angles=True):
        piece = piece.lstrip()
        while piece.startswith("#["):
            piece = piece[balanced(piece, 1, "[", "]"):].lstrip()
        fm = re.match(r"\s*(?:pub(?:\([^)]*\))?\s+)?(\w+)\s*:\s*(.+)", piece, re.S)
        if fm:
            fields.append((fm.group(1), fm.group(2)))
    return fields


def macro_reads(code):
    """`{macro: [(arity, {position: (fields, methods)})]}`: for each arm of a `macro_rules!` whose
    matcher is fragments alone, one a position (`$query:expr, $options:expr`), the names its
    transcriber reads off each fragment, or off a local bound to it (`let options = $options;`),
    as fields and as methods it calls. An arm with a literal token in its matcher (`@shape`,
    `ruled`) gives its fragments no position a call's arguments can be matched to, and is left."""
    out = {}
    for m in MACRO_RE.finditer(code):
        inner = code[m.end():balanced(code, m.end() - 1, "{", "}") - 1]
        i = 0
        while True:
            while i < len(inner) and (inner[i].isspace() or inner[i] == ";"):
                i += 1
            if i >= len(inner) or inner[i] not in BRACKETS:
                break
            matcher_end = balanced(inner, i, inner[i], BRACKETS[inner[i]])
            matcher = inner[i + 1:matcher_end - 1]
            arrow = re.match(r"\s*=>\s*", inner[matcher_end:])
            if not arrow:
                break
            k = matcher_end + arrow.end()
            if k >= len(inner) or inner[k] not in BRACKETS:
                break
            end = balanced(inner, k, inner[k], BRACKETS[inner[k]])
            body = inner[k + 1:end - 1]
            i = end
            pieces = [p for p in split_top(matcher, angles=False) if p.strip()]
            frags = [re.fullmatch(r"\s*\$(\w+)\s*:\s*\w+\s*", p) for p in pieces]
            if not frags or not all(frags):
                continue
            reads = {}
            for pos, frag in enumerate(frags):
                var = frag.group(1)
                names = [r"\$" + var] + [
                    r"\b" + re.escape(a) + r"\b"
                    for a in re.findall(r"\blet\s+(?:mut\s+)?(\w+)\s*=\s*\$" + var + r"\s*;", body)
                ]
                fields, methods = set(), set()
                for name in names:
                    fields.update(re.findall(name + r"\s*\.\s*(\w+)\b(?!\s*\()(?!\s*=[^=])", body))
                    methods.update(re.findall(name + r"\s*\.\s*(\w+)\s*\(", body))
                reads[pos] = (fields, methods)
            out.setdefault(m.group(1), []).append((len(frags), reads))
    return out


def carriers(code, structs):
    """`{(enum, variant): {field: struct}}`: each field of an enum's variant whose type names an
    options struct (`GetFrom::Session { options: *mut z_get_options_t, .. }`)."""
    out = {}
    for m in ENUM_RE.finditer(code):
        body = code[m.end():balanced(code, m.end() - 1, "{", "}") - 1]
        for piece in split_top(body, angles=False):
            piece = piece.lstrip()
            while piece.startswith("#["):
                piece = piece[balanced(piece, 1, "[", "]"):].lstrip()
            vm = re.match(r"(\w+)\s*\{(.*)\}\s*$", piece, re.S)
            if not vm:
                continue
            for fld, ty in struct_fields(vm.group(2)):
                named = [ident for ident in re.findall(r"\w+", ty) if ident in structs]
                if named:
                    out.setdefault((m.group(1), vm.group(1)), {})[fld] = named[0]
    return out


def arm_scope(body, start, at):
    """The text a binding made by the pattern from `start` to `at` is in scope over: the block or
    the expression of a `match` arm (`=> ..`), the block of an `if let` (`= .. {`); None for a
    pattern that is neither, a value written as a struct literal among them."""
    arm = re.match(r"\s*(?:if\b[^{}]*?)?=>\s*", body[at:])
    if arm:
        k = at + arm.end()
        if body[k:k + 1] == "{":
            return body[k + 1:balanced(body, k, "{", "}") - 1]
        depth = 0
        j = k
        while j < len(body):
            if body[j] in "([{":
                depth += 1
            elif body[j] in ")]}":
                if depth == 0:
                    break
                depth -= 1
            elif body[j] == "," and depth == 0:
                break
            j += 1
        return body[k:j]
    led = re.search(r"\bif\s+let\s+(?:\w+\s*::\s*)*$", body[max(0, start - 200):start])
    eq = re.match(r"\s*=(?![=>])", body[at:])
    if led and eq:
        return head_and_block(body, at + eq.end())[1]
    return None


def carried_seeds(body, carried):
    """`[(name, struct, scope)]`: each name a pattern of a carrying variant binds to its options
    field, with the text it is in scope over (`GetFrom::Session { options, .. } => { .. }`)."""
    seeds = []
    for (enum, variant), fields in carried.items():
        for pm in re.finditer(r"\b" + re.escape(enum) + r"\s*::\s*" + re.escape(variant) + r"\s*\{", body):
            end = balanced(body, pm.end() - 1, "{", "}")
            scope = arm_scope(body, pm.start(), end)
            if scope is None:
                continue
            for piece in split_top(body[pm.end():end - 1], angles=False):
                bm = re.fullmatch(
                    r"\s*(?:ref\s+)?(?:mut\s+)?(\w+)\s*(?::\s*(?:ref\s+)?(?:mut\s+)?(\w+))?\s*", piece
                )
                if bm and bm.group(1) in fields:
                    seeds.append((bm.group(2) or bm.group(1), fields[bm.group(1)], scope))
    return seeds


# A local the bytes of another pointer are cast to an options struct in: `let o = p.cast::<S>();`.
CAST_LOCAL_RE = re.compile(
    r"\blet\s+(?:mut\s+)?(\w+)\s*(?::[^=;]+)?=\s*(?:unsafe\s*\{\s*)?[\w.\s*()]*?\.\s*cast(?:_mut)?"
    r"\s*::\s*<\s*(?:\w+\s*::\s*)*(\w+_options_t)\s*>\s*\(\s*\)\s*\}?\s*;"
)


def cast_seeds(body, structs):
    """`[(name, struct, scope)]`: each local a body casts a pointer to an options struct into,
    with the rest of the body after it, where it is in scope."""
    return [
        (m.group(1), m.group(2), body[m.end():])
        for m in CAST_LOCAL_RE.finditer(body)
        if m.group(2) in structs
    ]


def named_struct(code, name):
    """(fields, whether `#[repr(C)]`) of the struct `name` of `code`, None when there is none."""
    m = re.search(r"\bstruct\s+" + re.escape(name) + r"\s*\{", code)
    if not m:
        return None
    attrs = re.split(r"[;}]", code[max(0, m.start() - 400):m.start()])[-1]
    fields = struct_fields(code[m.end():balanced(code, m.end() - 1, "{", "}") - 1])
    return fields, bool(re.search(r"\brepr\s*\(\s*C\b", attrs))


def alike(code, one, other):
    """The fields `one` and `other`, each `#[repr(C)]`, lay alike: those of the prefix they share
    by name and by type, in order, which a C layout lays at the same offsets."""
    a, b = named_struct(code, one), named_struct(code, other)
    if not a or not b or not a[1] or not b[1]:
        return set()
    same = set()
    for (fa, ta), (fb, tb) in zip(a[0], b[0]):
        if fa != fb or re.sub(r"\s+", "", ta).rstrip(",") != re.sub(r"\s+", "", tb).rstrip(","):
            break
        same.add(fa)
    return same


def head_reads(fns):
    """`{(fn name, position): [(head, {field}, sized)]}`: for each parameter whose bytes a function
    copies into a struct it holds (`MaybeUninit::<Head>`, the parameter and `head.as_mut_ptr()`
    handed to one call), the fields it reads off that head or off its `assume_init()`; and, with no
    head, whether it hands the parameter to `judge_size`, which reads its size."""
    out = {}
    for fname, params, body in fns:
        held = dict(HELD_RE.findall(body))
        for pos, pname, _ in positional_params(params):
            if pname is None:
                continue
            sized = bool(re.search(r"\bjudge_size\s*\(\s*" + re.escape(pname) + r"\b", body))
            if sized:
                out.setdefault((fname, pos), []).append((None, set(), True))
            for name, head in held.items():
                copied = False
                for m in CALL_RE.finditer(body):
                    args = split_top(body[m.end():balanced(body, m.end() - 1, "(", ")") - 1], angles=False)
                    if any(re.fullmatch(r"\s*" + re.escape(pname) + r"\s*", a) for a in args) and any(
                        re.search(r"\b" + re.escape(name) + r"\s*\.\s*as_mut_ptr\s*\(", a) for a in args
                    ):
                        copied = True
                        break
                if not copied:
                    continue
                names = {name} | set(re.findall(
                    r"\blet\s+(?:mut\s+)?(\w+)\s*=\s*(?:unsafe\s*\{\s*)?" + re.escape(name)
                    + r"\s*\.\s*assume_init(?:_ref)?\s*\(\s*\)",
                    body,
                ))
                fields = set()
                for n in names:
                    fields.update(re.findall(r"\b" + re.escape(n) + r"\s*\.\s*(\w+)\b(?!\s*\()(?!\s*=[^=])", body))
                out.setdefault((fname, pos), []).append((head, fields, False))
    return out


def analyse(sources):
    """(structs, functions, unread) over `{path: source text}`.

    `unread` is the set of `struct.field` that no function taking the struct, or
    one embedding it, reads.
    """
    code = "\n".join(strip_code(t) for t in sources.values())
    structs = parse_structs(code)
    fns = parse_functions(code)
    methods, by_trait = parse_methods(code, structs)
    generics = generic_reads(code)
    in_form = form_reads(code, structs, methods)
    macros = macro_reads(code)
    carried = carriers(code, structs)
    heads = head_reads(fns)

    def reads_through(struct, prefix, seen):
        """(struct.field, regex) for each field of `struct` reached from a receiver
        whose expression is `prefix`, and the same through every options struct it
        EMBEDS (the field's type names it), each through the embedding field's name."""
        for fld, ty in structs[struct]:
            field_path = prefix + r"\s*\.\s*" + re.escape(fld)
            yield f"{struct}.{fld}", field_path + r"\b(?!\s*=[^=])"
            for ident in re.findall(r"\w+", ty):
                if ident in structs and ident not in seen:
                    yield from reads_through(ident, field_path, seen | {ident})

    def embedded(struct):
        """[(embedding field, embedded struct)] of `struct`."""
        out = []
        for fld, ty in structs[struct]:
            for ident in re.findall(r"\w+", ty):
                if ident in structs:
                    out.append((fld, ident))
        return out

    def through(struct, prefix, seen):
        """(receiver regex, struct) for `struct` at `prefix` and for every options
        struct it embeds, each through the embedding field's name."""
        yield prefix, struct
        for fld, ident in embedded(struct):
            if ident not in seen:
                yield from through(ident, prefix + r"\s*\.\s*" + re.escape(fld), seen | {ident})

    def receivers(body, pname, struct):
        """Every expression in `body` that denotes a value of an options struct
        derived from parameter `pname`, as (regex, struct type): the parameter
        itself, a local bound to a reference to it or to a struct it embeds, and
        the `Some(x)` of `param.as_ref()`. An alias carries the TYPE it aliases,
        so `let c = &(*o).cache; c.priority` reads the cache's priority and not
        the publisher's."""
        base = r"(?:\(\s*\*\s*" + re.escape(pname) + r"\s*\)|\*\s*" + re.escape(pname) + r"\b|\b" + re.escape(pname) + r")"
        found = [(base, struct)]
        bound = set()
        for _ in range(4):
            grew = False
            for rx, typ in list(found):
                steps = [(rx, typ)]
                frontier = [(rx, typ, {typ})]
                while frontier:
                    f_rx, f_typ, f_seen = frontier.pop()
                    for f, s in embedded(f_typ):
                        if s in f_seen:
                            continue
                        step = (f_rx + r"\s*\.\s*" + re.escape(f), s)
                        steps.append(step)
                        frontier.append((step[0], s, f_seen | {s}))
                for path_rx, path_typ in steps:
                    for m in re.finditer(
                        r"\blet\s+(?:mut\s+)?(\w+)\s*(?::[^=;]+)?=\s*&\s*(?:mut\s+)?" + path_rx + r"\s*;",
                        body,
                    ):
                        name = m.group(1)
                        if (name, path_typ) not in bound:
                            bound.add((name, path_typ))
                            found.append((r"\b" + re.escape(name) + r"\b", path_typ))
                            grew = True
                for m in re.finditer(
                    r"\bmatch\s+(?:unsafe\s*\{\s*)?" + rx
                    + r"\s*\.\s*as_(?:ref|mut)\s*\(\s*\)\s*\}?\s*\{\s*Some\s*\(\s*(\w+)\s*\)",
                    body,
                ):
                    name = m.group(1)
                    if (name, typ) not in bound:
                        bound.add((name, typ))
                        found.append((r"\b" + re.escape(name) + r"\b", typ))
                        grew = True
                for m in re.finditer(
                    r"\bif\s+let\s+Some\s*\(\s*(\w+)\s*\)\s*=\s*(?:unsafe\s*\{\s*)?" + rx
                    + r"\s*\.\s*as_(?:ref|mut)\s*\(\s*\)",
                    body,
                ):
                    name = m.group(1)
                    if (name, typ) not in bound:
                        bound.add((name, typ))
                        found.append((r"\b" + re.escape(name) + r"\b", typ))
                        grew = True
                # A local holding `rx.as_ref()`, and the `Some(x)` of a `match` or an `if let` on it.
                for local in re.findall(
                    r"\blet\s+(?:mut\s+)?(\w+)\s*(?::[^=;]+)?=\s*(?:unsafe\s*\{\s*)?" + rx
                    + r"\s*\.\s*as_(?:ref|mut)\s*\(\s*\)\s*\}?\s*;",
                    body,
                ):
                    held = re.escape(local)
                    for name in re.findall(
                        r"\bmatch\s+" + held + r"\s*\{\s*Some\s*\(\s*(\w+)\s*\)", body
                    ) + re.findall(r"\bif\s+let\s+Some\s*\(\s*(\w+)\s*\)\s*=\s*" + held + r"\b(?!\s*\.)", body):
                        if (name, typ) not in bound:
                            bound.add((name, typ))
                            found.append((r"\b" + re.escape(name) + r"\b", typ))
                            grew = True
                for name in sorted(copy_names(body, rx)):
                    if (name, typ) not in bound:
                        bound.add((name, typ))
                        found.append((r"\b" + re.escape(name) + r"\b", typ))
                        grew = True
            if not grew:
                break
        return found

    read = set()
    views = set()

    def read_from(body, pname, ident):
        """What `body` reads of the options struct `ident` that `pname` holds."""
        for rx, typ in receivers(body, pname, ident):
            for name, scope in closures_of(body, rx):
                read_from(scope, name, typ)
            view_rx = (
                r"\baddr_of(?:_mut)?\s*!\s*\(\s*" + rx + r"\s*\.\s*(\w+)\s*\)"
                r"\s*\.\s*cast\s*::\s*<\s*(\w+)\s*>"
            )
            for m in re.finditer(view_rx, body):
                if m.group(2) in structs:
                    views.add((typ, m.group(1), m.group(2)))
            # A view takes an address and reads nothing; what it reads is the viewing
            # struct's, joined below.
            reads_body = re.sub(
                view_rx,
                lambda m: " " if m.group(2) in structs else m.group(0),
                body,
            )
            if any(f == "struct_size" for f, _ in structs[typ]) and re.search(
                read_in_of(rx), body
            ):
                read.add(f"{typ}.struct_size")
            for key, field_rx in reads_through(typ, rx, {typ}):
                if re.search(field_rx, reads_body):
                    read.add(key)
            for path_rx, path_typ in through(typ, rx, {typ}):
                for method, fields in methods.get(path_typ, {}).items():
                    if re.search(path_rx + r"\s*\.\s*" + re.escape(method) + r"\s*\(", body):
                        read.update(f"{path_typ}.{f}" for f in fields)
            # Handed to a generic function: what that function reads of the value through
            # the trait methods its bound names, resolved on this struct's impl, and its
            # struct_size where it hands the value to read_in.
            for callee in handed_to(body, [rx]):
                read.update(f"{typ}.{f}" for f in in_form.get(callee, {}).get(typ, ()))
                if callee not in generics:
                    continue
                pairs, sized = generics[callee]
                if sized and any(f == "struct_size" for f, _ in structs[typ]):
                    read.add(f"{typ}.struct_size")
                for trait, method in pairs:
                    fields = by_trait.get((trait, typ), {}).get(method, ())
                    read.update(f"{typ}.{f}" for f in fields)
            # Handed to a macro: what its transcriber reads off the fragment the argument fills, of
            # the fields and the methods this struct has.
            fields_of = {f for f, _ in structs[typ]}
            for m in MACRO_CALL_RE.finditer(body):
                if m.group(1) not in macros:
                    continue
                args = split_top(body[m.end():balanced(body, m.end() - 1, "(", ")") - 1], angles=False)
                for pos, arg in enumerate(args):
                    if not re.fullmatch(r"\s*(?:&\s*(?:mut\s+)?)?(?:" + rx + r")\s*", arg):
                        continue
                    for arity, reads in macros[m.group(1)]:
                        if arity != len(args) or pos not in reads:
                            continue
                        fields, called = reads[pos]
                        read.update(f"{typ}.{f}" for f in fields & fields_of)
                        for method in called:
                            read.update(f"{typ}.{f}" for f in methods.get(typ, {}).get(method, ()))
            # Its bytes handed to a body that copies them into a head and reads the head: each field
            # the head reads that the struct lays alike, and its size where the body judges it.
            cast_arg = r"\s*(?:" + rx + r")\s*\.\s*cast(?:_mut)?\s*(?:::\s*<[^<>]*>\s*)?\(\s*\)\s*"
            for m in CALL_RE.finditer(body):
                args = split_top(body[m.end():balanced(body, m.end() - 1, "(", ")") - 1], angles=False)
                for pos, arg in enumerate(args):
                    if not re.fullmatch(cast_arg, arg):
                        continue
                    for head, fields, sized in heads.get((m.group(1), pos), []):
                        if head:
                            read.update(f"{typ}.{f}" for f in fields & alike(code, typ, head))
                        if sized and "struct_size" in fields_of:
                            read.add(f"{typ}.struct_size")

    for fname, params, body in fns:
        if fname.endswith("_default"):
            continue
        for pname, ptype in split_params(params):
            for ident in set(re.findall(r"\w+", ptype)):
                if ident in structs:
                    read_from(body, pname, ident)
        # A local a pointer is cast into the struct in, and a name a pattern of a variant carrying
        # the struct binds, read over what each is in scope over.
        for pname, ident, scope in cast_seeds(body, structs) + carried_seeds(body, carried):
            read_from(scope, pname, ident)
    # A facts table reads a field where it lies, by its offset: each field a table's initializer
    # names in `field_at!` or `offset_of!` is read. A layout pin's `offset_of!` in a const
    # assertion is no table's, and reads nothing.
    for table in facts_tables(code):
        for fm in FACTS_FIELD_RE.finditer(table):
            typ, fld = fm.group(1), fm.group(2)
            if typ in structs and any(f == fld for f, _ in structs[typ]):
                read.add(f"{typ}.{fld}")
    # A field of a viewed tail is read where the same field of the struct it is viewed as is; a
    # view of a view is joined by the next pass.
    grew = True
    while grew:
        grew = False
        for typ, start, target in sorted(views):
            names = [f for f, _ in structs[typ]]
            if start not in names:
                continue
            seen_as = {f for f, _ in structs[target]}
            for fld in names[names.index(start):]:
                key = f"{typ}.{fld}"
                if fld in seen_as and f"{target}.{fld}" in read and key not in read:
                    read.add(key)
                    grew = True
    unread = set()
    for name, fields in structs.items():
        for fld, _ in fields:
            if fld.startswith("_"):
                continue
            if f"{name}.{fld}" not in read:
                unread.add(f"{name}.{fld}")
    return structs, fns, unread


# A door that writes an options struct's defaults, the one writer it hands the struct to (called
# as a function: a method of the same name is another writer), and what a body that writes by
# hand holds.
DEFAULT_DOOR_RE = re.compile(r"_options_default$")
DEFAULT_WRITER = "write_defaults"
WRITER_CALL_RE = re.compile(r"(?<![\w.])(?:\w+\s*::\s*)*" + DEFAULT_WRITER + r"\s*\(")
HAND_WRITES = (
    ("an assignment", re.compile(r"(?<![=!<>])=(?![=>])")),
    (
        "a raw write",
        re.compile(
            r"\b(?:write|write_unaligned|write_volatile|write_bytes|copy|copy_nonoverlapping"
            r"|copy_from_slice|set_field|as_mut)\s*\("
        ),
    ),
    ("another default door", re.compile(r"\b\w+_default\s*\(")),
)


def default_doors(fns):
    """(findings, doors judged) for the options default doors among `fns`: each door whose body
    does not call the one writer, or writes a field of its struct itself, is a finding, and so is
    a crate with no writer or with two."""
    findings = []
    doors = 0
    for fname, _params, body in fns:
        if not DEFAULT_DOOR_RE.search(fname):
            continue
        doors += 1
        if not WRITER_CALL_RE.search(body):
            findings.append(f"{fname} writes its defaults by hand: it does not call `{DEFAULT_WRITER}`")
            continue
        for what, rx in HAND_WRITES:
            if rx.search(body):
                findings.append(f"{fname} writes by hand beside `{DEFAULT_WRITER}`: {what}")
                break
    writers = sum(1 for fname, _, _ in fns if fname == DEFAULT_WRITER)
    if writers != 1:
        findings.append(f"the crate defines `fn {DEFAULT_WRITER}` {writers} time(s), not once")
    return findings, doors


def judge(structs, unread, exceptions):
    """Findings as a list of strings; empty means the tree is answered."""
    findings = []
    all_fields = {f"{n}.{f}" for n, fs in structs.items() for f, _ in fs}
    for field in sorted(unread - set(exceptions)):
        findings.append(f"unread and unlisted: {field}")
    for field in sorted(set(exceptions) - unread):
        if field in all_fields:
            findings.append(f"listed but now READ (strike the reason): {field}")
        else:
            findings.append(f"listed but no such field: {field}")
    return findings


def pin_binding_findings(read_at, live_pins, repo):
    """Findings for the bond between the reasons and the pico pin; empty means bound."""
    live = live_pins.get(repo)
    if not live:
        return [
            f"the tree's pico pin cannot be read ({repo} is not among its submodule pins), "
            "so REASONS_READ_AT binds to nothing"
        ]
    if live != read_at:
        return [
            f"UNREAD_WITH_REASON was read at pico {read_at} and the tree now pins pico {live}: "
            f"re-read every reason against {live}, then move REASONS_READ_AT with them"
        ]
    return []


def read_sources():
    if not os.path.isdir(SRC_DIR):
        print(f"pico-option-field-readers: INPUT ERROR: {SRC_DIR} is not a directory", file=sys.stderr)
        sys.exit(2)
    sources = {}
    for name in sorted(os.listdir(SRC_DIR)):
        if name.endswith(".rs"):
            with open(os.path.join(SRC_DIR, name), encoding="utf-8") as fh:
                sources[name] = fh.read()
    return sources


def check():
    structs, fns, unread = analyse(read_sources())
    total = sum(len(fs) for fs in structs.values())
    print(
        f"pico-option-field-readers: {len(structs)} options struct(s), {total} field(s), "
        f"{len(fns)} function(s) parsed, {len(unread)} unread, {len(UNREAD_WITH_REASON)} listed"
    )
    if len(structs) < MIN_STRUCTS or len(fns) < MIN_FUNCTIONS:
        print(
            f"pico-option-field-readers: INPUT ERROR: {len(structs)} struct(s) (floor {MIN_STRUCTS}) "
            f"and {len(fns)} function(s) (floor {MIN_FUNCTIONS}); the parse has stopped reading the "
            "crate, so this gate measured nothing",
            file=sys.stderr,
        )
        return 2
    findings = judge(structs, unread, UNREAD_WITH_REASON)
    pin_findings = pin_binding_findings(REASONS_READ_AT, urd.submodule_pins(), PICO_REPO)
    door_findings, doors = default_doors(fns)
    print(f"pico-option-field-readers: {doors} options default door(s) judged for the one writer")
    if doors < MIN_DEFAULT_DOORS:
        print(
            f"pico-option-field-readers: INPUT ERROR: {doors} options default door(s) (floor "
            f"{MIN_DEFAULT_DOORS}); the parse has stopped finding the doors, so the writer rule "
            "measured nothing",
            file=sys.stderr,
        )
        return 2
    for f in findings + pin_findings + door_findings:
        print(f"  FAIL {f}")
    if findings:
        print(
            "pico-option-field-readers: FAIL -- a field of a pico options struct that no function "
            "reads is a program's request that does nothing. Read it, or list it in "
            "UNREAD_WITH_REASON with the reason (pico ignores it too, pico overwrites it, ...)."
        )
    if pin_findings:
        print(
            "pico-option-field-readers: FAIL -- the reasons in UNREAD_WITH_REASON are claims about "
            "one pico release. A reason carried across a pin bump is one nobody re-read."
        )
    if door_findings:
        print(
            "pico-option-field-readers: FAIL -- an options default written by hand is one a door's "
            "read can part from. Give the struct a row (`crate::option_defaults::Defaults`) and "
            f"hand it to `{DEFAULT_WRITER}`, which is the crate's one writer."
        )
    if findings or pin_findings or door_findings:
        return 1
    print(
        "pico-option-field-readers: OK -- every options field is read or carries its reason, and "
        "every options default door hands its struct to the one writer"
    )
    return 0


def selftest():
    base = """
        pub struct a_options_t { pub x: i32, pub y: i32, pub _pad: u8 }
        pub unsafe extern "C" fn take_a(o: *const a_options_t) -> i32 { (*o).x }
        pub unsafe extern "C" fn a_options_default(o: *mut a_options_t) { (*o).y = 0; (*o).x = 0; }
    """
    _, _, unread = analyse({"a.rs": base})
    assert unread == {"a_options_t.y"}, f"a write in a default and in an assignment is not a read: {unread}"

    commented = base.replace("(*o).x }", "(*o).x /* .y */ } // .y")
    _, _, unread = analyse({"a.rs": commented})
    assert unread == {"a_options_t.y"}, f"a field in a comment is not a read: {unread}"

    in_string = base.replace("(*o).x }", '(*o).x + "a.y".len() as i32 }')
    _, _, unread = analyse({"a.rs": in_string})
    assert unread == {"a_options_t.y"}, f"a field in a string is not a read: {unread}"

    gated = """
        pub struct a_options_t {
            #[cfg(feature = "one")]
            pub x: i32,
            #[cfg(feature = "two")] #[allow(dead_code)]
            pub y: i32,
        }
        pub unsafe extern "C" fn take_a(o: *const a_options_t) -> i32 { (*o).x }
    """
    structs, _, unread = analyse({"a.rs": gated})
    assert [f for f, _ in structs["a_options_t"]] == ["x", "y"], (
        f"a field behind attributes is still a field: {structs['a_options_t']}"
    )
    assert unread == {"a_options_t.y"}, f"an attributed field is read or unread like any other: {unread}"

    # A method of the struct that reads a field off `self`, called on the parameter,
    # reads that field; the same method left uncalled, or a same-named method of
    # ANOTHER struct called on the parameter's embedded field, does not.
    method = """
        pub struct a_options_t { pub x: i32, pub y: i32 }
        impl a_options_t {
            #[cfg(feature = "one")]
            unsafe fn take(&self) -> i32 { self.x }
            #[cfg(not(feature = "one"))]
            unsafe fn take(&self) -> i32 { 0 }
            fn unused(&self) -> i32 { self.y }
        }
        pub unsafe extern "C" fn take_a(o: *const a_options_t) -> i32 { (*o).take() }
    """
    _, _, unread = analyse({"a.rs": method})
    assert unread == {"a_options_t.y"}, f"a called method reads what it reads off self, an uncalled one nothing: {unread}"
    method_collision = """
        pub struct a_options_t { pub x: i32 }
        impl a_options_t { fn take(&self) -> i32 { self.x } }
        pub struct b_options_t { pub inner: a_options_t, pub x: i32 }
        impl b_options_t { fn take(&self) -> i32 { self.x } }
        pub unsafe extern "C" fn take_b(o: *const b_options_t) -> i32 { (*o).inner.take() }
    """
    _, _, unread = analyse({"a.rs": method_collision})
    assert unread == {"b_options_t.x"}, f"a method is resolved on its receiver's type: {unread}"

    read_y = base.replace("(*o).x }", "(*o).x + (*o).y }")
    _, _, unread = analyse({"a.rs": read_y})
    assert unread == set(), f"a read of y must clear it: {unread}"

    embedded = base + """
        pub struct b_options_t { pub inner: a_options_t, pub z: bool }
        pub unsafe extern "C" fn take_b(o: *const b_options_t) -> i32 { (*o).inner.y + (*o).z as i32 }
    """
    _, _, unread = analyse({"a.rs": embedded})
    assert unread == set(), f"a read through the struct that EMBEDS it counts: {unread}"

    # THE CONTROL THAT FOUND THE FIRST CUT WEAK (R2991): two structs with a field of
    # the same name, one embedded in the function's parameter. Matching `.priority`
    # anywhere satisfied the publisher's field with the cache's, and the real tree
    # stayed green with the publisher's priority read deleted. The read has to go
    # through the receiver and the embedding field's name.
    collision = """
        pub struct pub_options_t { pub priority: i32, pub encoding: u8 }
        pub struct cache_options_t { pub priority: i32 }
        pub struct adv_options_t { pub publisher_options: pub_options_t, pub cache: cache_options_t }
        pub unsafe extern "C" fn take_adv(o: *const adv_options_t) -> i32 {
            (*o).cache.priority + (*o).publisher_options.encoding as i32
        }
    """
    _, _, unread = analyse({"a.rs": collision})
    assert unread == {"pub_options_t.priority"}, f"a same-named field of another struct is not a read: {unread}"

    receiver_only = """
        pub struct a_options_t { pub x: i32 }
        pub unsafe extern "C" fn take_a(o: *const a_options_t, meta: &Meta) -> i32 { meta.x }
    """
    _, _, unread = analyse({"a.rs": receiver_only})
    assert unread == {"a_options_t.x"}, f"a field read off some OTHER receiver is not a read: {unread}"

    aliased = """
        pub struct a_options_t { pub x: i32 }
        pub unsafe extern "C" fn take_a(o: *const a_options_t) -> i32 { let alias = &*o; alias.x }
    """
    _, _, unread = analyse({"a.rs": aliased})
    assert unread == set(), f"a local bound to a reference to the parameter is the parameter: {unread}"

    # An alias carries the TYPE it aliases: the cache's local reads the cache's
    # priority, and the publisher's stays unread -- the collision control again,
    # now through a local.
    alias_collision = """
        pub struct pub_options_t { pub priority: i32 }
        pub struct cache_options_t { pub priority: i32 }
        pub struct adv_options_t { pub publisher_options: pub_options_t, pub cache: cache_options_t }
        pub unsafe extern "C" fn take_adv(o: *const adv_options_t) -> i32 {
            let c = &(*o).cache;
            c.priority
        }
    """
    _, _, unread = analyse({"a.rs": alias_collision})
    assert unread == {"pub_options_t.priority", "adv_options_t.publisher_options"}, unread

    alias_embedded = alias_collision.replace("let c = &(*o).cache;", "let c = &(*o).publisher_options;")
    _, _, unread = analyse({"a.rs": alias_embedded})
    assert unread == {"cache_options_t.priority", "adv_options_t.cache"}, unread

    two_levels = """
        pub struct leaf_options_t { pub on: bool, pub period: u64 }
        pub struct mid_options_t { pub leaf: leaf_options_t, pub other: u8 }
        pub struct top_options_t { pub mid: mid_options_t }
        pub unsafe extern "C" fn take_top(o: *const top_options_t) -> u64 {
            let last = &(*o).mid.leaf;
            if last.on { last.period } else { 0 }
        }
    """
    _, _, unread = analyse({"t.rs": two_levels})
    assert unread == {"mid_options_t.other"}, f"an alias of a struct two levels down is followed: {unread}"

    as_ref_form = """
        pub struct s_options_t { pub what: u8, pub timeout_ms: u32 }
        pub unsafe fn scout(options: *const s_options_t) -> u32 {
            match options.as_ref() { Some(o) => o.what as u32 + o.timeout_ms, None => 0 }
        }
    """
    _, _, unread = analyse({"s.rs": as_ref_form})
    assert unread == set(), f"the Some(x) of param.as_ref() is the parameter: {unread}"

    if_let_form = as_ref_form.replace(
        "match options.as_ref() { Some(o) => o.what as u32 + o.timeout_ms, None => 0 }",
        "if let Some(o) = options.as_ref() { o.what as u32 + o.timeout_ms } else { 0 }",
    )
    _, _, unread = analyse({"s.rs": if_let_form})
    assert unread == set(), f"so is the binding of an if-let: {unread}"

    # So is the parameter of a closure a method of the `Option` hands the value to, over the
    # closure's own body and nowhere else, whichever argument it is and whether the `Option` is a
    # local or not; a closure that reads another value, or none, reads nothing of it.
    arm = "match options.as_ref() { Some(o) => o.what as u32 + o.timeout_ms, None => 0 }"
    whole = "|o| (i64::from(o.what) as u8, o.timeout_ms)"
    both = {"s_options_t.what", "s_options_t.timeout_ms"}
    for called, left in (
        (f"options.as_ref().map({whole})", set()),
        ("options\n.as_ref()\n.map(|o: &s_options_t| { let n = o.timeout_ms; n + o.what as u32 },\n)", set()),
        (f"unsafe {{ options.as_ref() }}.map_or((0, 0), {whole})", set()),
        (f"let held = unsafe {{ options.as_ref() }}; held.map({whole})", set()),
        ("let n = o.timeout_ms; options.as_ref().map(|o| o.what)", {"s_options_t.timeout_ms"}),
        ("options.as_ref().map(|_| (o.what, o.timeout_ms))", both),
        (f"others.as_ref().map({whole})", both),
        ("options.as_ref().map_or(o.what, |p| p.timeout_ms as u8)", {"s_options_t.what"}),
    ):
        _, _, unread = analyse({"s.rs": as_ref_form.replace(arm, called)})
        assert unread == left, f"a closure of the value reads what it reads off it: {called}: {unread}"

    shadowed = """
        pub struct a_options_t { pub x: i32 }
        pub unsafe extern "C" fn take_a(options: *const a_options_t) -> i32 { let options = &*options; options.x }
    """
    _, _, unread = analyse({"a.rs": shadowed})
    assert unread == set(), f"re-binding the parameter's own name is a read of it: {unread}"

    only_b = """
        pub struct a_options_t { pub x: i32 }
        pub struct b_options_t { pub inner: a_options_t, pub z: bool }
        pub unsafe extern "C" fn take_b(o: *const b_options_t) -> bool { (*o).z }
    """
    _, _, unread = analyse({"a.rs": only_b})
    assert unread == {"a_options_t.x", "b_options_t.inner"}, f"embedding is not reading: {unread}"

    other_fn = base + "pub fn unrelated(v: i32) -> i32 { v.y }"
    _, _, unread = analyse({"a.rs": other_fn})
    assert unread == {"a_options_t.y"}, f"a function that does not take the struct reads nothing of it: {unread}"

    fn_pointer_param = """
        pub struct c_options_t { pub cb: Option<unsafe extern "C" fn(i32) -> i32>, pub n: u8 }
        pub unsafe extern "C" fn take_c(o: *const c_options_t) -> u8 { (*o).n }
    """
    structs, _, unread = analyse({"c.rs": fn_pointer_param})
    assert [f for f, _ in structs["c_options_t"]] == ["cb", "n"], "a fn-pointer type holds commas and parens"
    assert unread == {"c_options_t.cb"}, unread

    # A door that views its tail as another struct's reads, through the body that reads that
    # struct, the fields the body reads, from the viewed field on; taking the address reads
    # nothing, and a field before the view, or one the body leaves unread, stays unread.
    viewed = """
        pub struct del_options_t { pub cc: u8, pub ts: u64, pub att: u8 }
        pub struct put_options_t { pub enc: u8, pub cc: u8, pub ts: u64, pub att: u8 }
        unsafe fn body(sample: *const del_options_t) -> u64 {
            if let Some(sample) = sample.as_ref() { sample.ts + sample.att as u64 } else { 0 }
        }
        pub unsafe extern "C" fn put(options: *const put_options_t) -> u64 {
            body(core::ptr::addr_of!((*options).cc).cast::<del_options_t>())
        }
    """
    _, _, unread = analyse({"v.rs": viewed})
    assert unread == {"del_options_t.cc", "put_options_t.cc", "put_options_t.enc"}, (
        f"a view reads what the viewing body reads, and its own field by no address: {unread}"
    )
    unviewed = viewed.replace(".cast::<del_options_t>()", ".cast::<u8>()")
    _, _, unread = analyse({"v.rs": unviewed})
    assert unread == {
        "del_options_t.cc", "put_options_t.enc", "put_options_t.ts", "put_options_t.att"
    }, f"a cast to no options struct is no view, and the address a read as before: {unread}"

    # `read_in` reads the `struct_size` of the struct it is handed, and nothing else of it.
    sized = """
        pub struct z_options_t { pub struct_size: usize, pub n: u8 }
        pub unsafe extern "C" fn take(options: *const z_options_t) -> u8 {
            match crate::sized_in::read_in(options) { Ok(options) => options.n, Err(_) => 0 }
        }
    """
    _, _, unread = analyse({"z.rs": sized})
    assert unread == set(), f"read_in reads struct_size: {unread}"
    _, _, unread = analyse({"z.rs": sized.replace("read_in(options)", "copy_in(options)")})
    assert unread == {"z_options_t.struct_size"}, f"only read_in reads struct_size: {unread}"

    # A copy read_in made is the parameter: a let bound to it, and an Ok arm of a match on it.
    copied = """
        pub struct c_options_t { pub struct_size: usize, pub a: u8, pub b: u8, pub c: u8 }
        pub unsafe extern "C" fn one(ext: *const c_options_t) -> u8 {
            let read = match crate::sized_in::read_in(ext) { Ok(read) => read, Err(_) => return 0 };
            read.a
        }
        pub unsafe extern "C" fn two(ext: *const c_options_t) -> u8 {
            match unsafe { crate::sized_in::read_in(ext) } { Ok(got) if got.b == 0 => 1, _ => 0 }
        }
    """
    _, _, unread = analyse({"c.rs": copied})
    assert unread == {"c_options_t.c"}, f"a field read off a read_in copy is read: {unread}"
    _, _, unread = analyse({"c.rs": copied.replace("match crate::sized_in::read_in(ext)", "match copy_in(ext)")})
    assert unread == {"c_options_t.a", "c_options_t.c"}, f"a value read_in did not make is no copy: {unread}"

    # A trait impl's method reads what it reads off self where a generic function the door hands
    # the struct to calls it, resolved through the generic's bound; struct_size where that
    # function hands the value to read_in; through a generic it hands the value on to.
    traits = """
        pub struct w_options_t { pub struct_size: usize, pub q: u8, pub r: u8, pub z: u8 }
        pub struct v_options_t { pub struct_size: usize, pub q: u8 }
        trait Opts { fn members(&self) -> u8; fn reserved_zero(&self) -> bool; }
        trait Other { fn members(&self) -> u8; }
        impl Opts for w_options_t {
            fn members(&self) -> u8 { self.q }
            fn reserved_zero(&self) -> bool { self.r == 0 }
        }
        impl Other for w_options_t { fn members(&self) -> u8 { self.z } }
        impl Opts for v_options_t {
            fn members(&self) -> u8 { self.q }
            fn reserved_zero(&self) -> bool { true }
        }
        unsafe fn inner<T: Opts>(at: *const T) -> u8 {
            let read = match unsafe { crate::sized_in::read_in(at) } {
                Ok(read) => read,
                Err(_) => return 0,
            };
            if read.reserved_zero() { read.members() } else { 0 }
        }
        unsafe fn outer<T>(at: *const T) -> u8 where T: Opts { inner(at) }
        pub unsafe extern "C" fn door(ext: *const w_options_t) -> u8 { unsafe { outer(ext) } }
    """
    absent = {"v_options_t.struct_size", "v_options_t.q"}
    _, _, unread = analyse({"t.rs": traits})
    assert unread == {"w_options_t.z"} | absent, (
        f"a generic reads through its bound's methods, not another trait's: {unread}"
    )
    _, _, unread = analyse({"t.rs": traits.replace(
        "if read.reserved_zero() { read.members() } else { 0 }", "read.members()"
    )})
    assert unread == {"w_options_t.r", "w_options_t.z"} | absent, (
        f"a trait method the generic never calls reads nothing: {unread}"
    )
    _, _, unread = analyse({"t.rs": traits.replace("crate::sized_in::read_in(at)", "copy_in(at)")})
    assert unread == {"w_options_t.struct_size", "w_options_t.q", "w_options_t.r", "w_options_t.z"} | absent, (
        f"without read_in no struct_size, and no copy to call the methods on: {unread}"
    )
    _, _, unread = analyse({"t.rs": traits.replace("{ inner(at) }", "{ inner(core::ptr::null::<T>()) }")})
    assert unread == {"w_options_t.struct_size", "w_options_t.q", "w_options_t.r", "w_options_t.z"} | absent, (
        f"a generic that hands another value on reads nothing of this one: {unread}"
    )
    _, _, unread = analyse({"t.rs": traits.replace("{ unsafe { outer(ext) } }", "{ unsafe { outer(core::ptr::null()) } }")})
    assert unread == {"w_options_t.struct_size", "w_options_t.q", "w_options_t.r", "w_options_t.z"} | absent, (
        f"a generic the door does not hand the parameter to reads nothing of it: {unread}"
    )
    _, _, unread = analyse({"t.rs": traits.replace("{ unsafe { outer(ext) } }", "{ (*ext).reserved_zero() as u8 }")})
    assert unread == {"w_options_t.struct_size", "w_options_t.q", "w_options_t.z"} | absent, (
        f"a trait impl's method called on the parameter reads what it reads off self: {unread}"
    )

    # A struct read in a form is read where the one body's arm of that form reads the struct it
    # shows, and through another struct only in the fields held to lie alike.
    formed = """
        pub struct p_options_t { pub struct_size: usize, pub q: u8, pub l: u8 }
        pub struct d_options_t { pub struct_size: usize, pub q: u8, pub r: u8 }
        pub struct e_options_t { pub struct_size: usize, pub q: u8, pub r: u8 }
        trait Opts { const FORM: Form; }
        enum Form { P, D }
        impl Opts for p_options_t { const FORM: Form = Form::P; }
        impl Opts for d_options_t { const FORM: Form = Form::D; }
        impl Opts for e_options_t { const FORM: Form = Form::D; }
        impl p_options_t { fn members(&self) -> u8 { self.q + self.l } }
        impl d_options_t { fn members(&self) -> u8 { self.q } }
        lies_as_a_d!(e_options_t: struct_size, #[cfg(feature = "r")] q, r);
        unsafe fn of<T: Opts>(at: *const T) -> u8 { unsafe { of_form(at.cast::<u8>(), T::FORM) } }
        unsafe fn of_form(at: *const u8, form: Form) -> u8 {
            let code = unsafe { crate::sized_in::judge_size(at, 3, 3) };
            let mut held = core::mem::MaybeUninit::<p_options_t>::zeroed();
            match form {
                Form::P => { let read = unsafe { held.assume_init_ref() }; read.members() }
                Form::D => {
                    let read = unsafe { &*held.as_ptr().cast::<d_options_t>() };
                    read.members() + read.r
                }
            }
        }
        pub unsafe extern "C" fn p(ext: *const p_options_t) -> u8 { unsafe { of(ext) } }
        pub unsafe extern "C" fn d(ext: *const d_options_t) -> u8 { unsafe { of(ext) } }
        pub unsafe extern "C" fn e(ext: *const e_options_t) -> u8 { unsafe { of(ext) } }
    """
    _, _, unread = analyse({"m.rs": formed})
    assert unread == set(), f"each form's arm reads its struct, and one that lies alike: {unread}"
    _, _, unread = analyse({"m.rs": formed.replace("self.q + self.l", "self.q")})
    assert unread == {"p_options_t.l"}, f"a field no method of the struct shown reads: {unread}"
    _, _, unread = analyse({"m.rs": formed.replace("read.members() + read.r", "read.members()")})
    assert unread == {"d_options_t.r", "e_options_t.r"}, (
        f"a field the form's arm does not read is unread of every struct of the form: {unread}"
    )
    _, _, unread = analyse({"m.rs": formed.replace("] q, r);", "] q);")})
    assert unread == {"e_options_t.r"}, f"a field not held to lie alike is not read: {unread}"
    _, _, unread = analyse({"m.rs": formed.replace("judge_size(at, 3, 3)", "judge_size(b, 3, 3)")})
    assert unread == {"p_options_t.struct_size", "d_options_t.struct_size", "e_options_t.struct_size"}, (
        f"a size that is not judged is not read: {unread}"
    )
    _, _, unread = analyse({"m.rs": formed.replace("T::FORM)", "Form::P)")})
    assert len(unread) == 9, f"bytes handed on with no form of the struct's are not read: {unread}"
    _, _, unread = analyse({"m.rs": formed.replace("e(ext: *const e_options_t) -> u8 { unsafe { of(ext) } }", "e(ext: *const e_options_t) -> u8 { 0 }")})
    assert unread == {"e_options_t.struct_size", "e_options_t.q", "e_options_t.r"}, (
        f"a door that hands the struct to no reader reads nothing: {unread}"
    )

    # A facts table's static reads the fields it names by offset, in either spelling; the same
    # names in a table of another type, or a layout pin's `offset_of!` in a const, read nothing.
    facts = """
        pub struct a_options_t { pub x: i32, pub c: Pair, pub y: i32, pub z: i32 }
        pub(crate) struct GetFacts { x: usize, c: usize, y: Option<usize> }
        pub(crate) static A: GetFacts = GetFacts {
            x: crate::option_fields::field_at!(a_options_t, x: i32),
            c: field_at!(a_options_t, c.mode: i32),
            y: Some(core::mem::offset_of!(a_options_t, y)),
        };
        const _: () = assert!(core::mem::offset_of!(a_options_t, z) == 12);
    """
    _, _, unread = analyse({"f.rs": facts})
    assert unread == {"a_options_t.z"}, f"a facts static reads what it names, a pin nothing: {unread}"
    defaults_row = facts.replace("y: Some(core::mem::offset_of!(a_options_t, y)),", "") + """
        const A_DEFAULTS: Defaults = defaults!(a_options_t, &[
            preset!(a_options_t, y: i32 = 1),
            crate::option_defaults::preset!(a_options_t, z: i32 = 2),
        ]);
    """
    _, _, unread = analyse({"f.rs": defaults_row})
    assert unread == {"a_options_t.y", "a_options_t.z"}, (
        f"a default's row names the fields it writes, and reads none: {unread}"
    )
    _, _, unread = analyse({"f.rs": facts.replace("static A: GetFacts", "static A: Table")})
    assert unread == {"a_options_t.x", "a_options_t.c", "a_options_t.y", "a_options_t.z"}, (
        f"a static of no facts type reads nothing: {unread}"
    )
    # A const a facts static names is part of its table, through another const too; one no static
    # reaches (a default's row names it and reads nothing), or of no facts type, reads nothing.
    nested = """
        pub struct a_options_t { pub x: i32, pub y: i32, pub z: i32 }
        const DEEP: DeepFacts = DeepFacts { z: field_at!(a_options_t, z: i32) };
        const LEVELS: LevelFacts = LevelFacts { y: field_at!(a_options_t, y: i32), deep: DEEP };
        const A_DEFAULTS: Defaults = defaults!(a_options_t, &LEVELS.defaults());
        static A: SendFacts = SendFacts { x: field_at!(a_options_t, x: i32), levels: Some(LEVELS) };
    """
    _, _, unread = analyse({"f.rs": nested})
    assert unread == set(), f"a facts const a facts static names is read with it: {unread}"
    _, _, unread = analyse({"f.rs": nested.replace("Some(LEVELS)", "None")})
    assert unread == {"a_options_t.y", "a_options_t.z"}, (
        f"a facts const no facts static names reads nothing: {unread}"
    )
    by_row = nested.replace("static A: SendFacts = SendFacts {", "static A: door::DeclareRow = DeclareRow {")
    _, _, unread = analyse({"f.rs": by_row})
    assert unread == set(), f"a door's row reads the facts it names, and its own: {unread}"
    _, _, unread = analyse({"f.rs": by_row.replace("door::DeclareRow", "door::Row")})
    assert unread == {"a_options_t.x", "a_options_t.y", "a_options_t.z"}, (
        f"a static of another row reads nothing: {unread}"
    )
    _, _, unread = analyse({"f.rs": nested.replace("LEVELS: LevelFacts", "LEVELS: Levels")})
    assert unread == {"a_options_t.y", "a_options_t.z"}, (
        f"a const of no facts type is no part of a table: {unread}"
    )

    # Every options default door hands its struct to the one writer and writes nothing itself; the
    # crate has that writer once. Each red arm is one way a default is written by hand.
    writer = "pub(crate) unsafe fn write_defaults(options: *mut c_void, row: Defaults) {}\n"
    by_row = """
        pub unsafe extern "C" fn a_options_default(o: *mut a_options_t) {
            unsafe { crate::option_defaults::write_defaults(o.cast(), A_DEFAULTS) };
        }
        pub unsafe extern "C" fn b_options_default(o: *mut b_options_t) -> z_result_t {
            guarded(|| {
                if o.is_null() {
                    return Z_ERR_NULL;
                }
                unsafe { write_defaults(o.cast(), B_DEFAULTS) };
                Z_OK
            })
        }
        pub unsafe extern "C" fn z_config_default(c: *mut z_owned_config_t) { (*c).x = 1; }
    """
    found, doors = default_doors(parse_functions(strip_code(writer + by_row)))
    assert (found, doors) == ([], 2), (
        f"a door that hands its struct to the one writer is green, and a default door of no options "
        f"struct is not judged: {found} {doors}"
    )
    for name, body, why in [
        ("a field written", "(*o).y = 0;", "it does not call"),
        ("the whole struct written", "*o = a_options_t { x: 0, y: 1 };", "it does not call"),
        (
            "a field written beside the writer",
            "write_defaults(o.cast(), A_DEFAULTS); (*o).y += 1;",
            "an assignment",
        ),
        (
            "a raw write beside the writer",
            "write_defaults(o.cast(), A_DEFAULTS); o.cast::<u8>().write_bytes(0, 1);",
            "a raw write",
        ),
        (
            "a part filled by another door",
            "c_options_default(&mut (*o).c); write_defaults(o.cast(), A_DEFAULTS);",
            "another default door",
        ),
        ("a method of the writer's name", "A_DEFAULTS.write_defaults(o.cast());", "it does not call"),
    ]:
        door = f"pub unsafe extern \"C\" fn a_options_default(o: *mut a_options_t) {{ {body} }}"
        found, doors = default_doors(parse_functions(strip_code(writer + door)))
        assert doors == 1 and len(found) == 1 and why in found[0], f"{name} is red: {found}"
    in_comment = 'pub unsafe extern "C" fn a_options_default(o: *mut a_options_t) { /* write_defaults( */ }'
    found, _ = default_doors(parse_functions(strip_code(writer + in_comment)))
    assert len(found) == 1, f"a writer named in a comment is no call: {found}"
    found, _ = default_doors(parse_functions(strip_code(by_row)))
    assert found == ["the crate defines `fn write_defaults` 0 time(s), not once"], found
    found, _ = default_doors(parse_functions(strip_code(writer + writer + by_row)))
    assert found == ["the crate defines `fn write_defaults` 2 time(s), not once"], found

    # A macro reads what its transcriber reads off the fragment an argument fills, directly or
    # through a local bound to it; the same macro handed the struct in another position, or not
    # handed it, reads nothing. A `match` on the `as_ref()` of an `unsafe` block binds as one
    # outside it does.
    macro_shape = """
        pub struct q_options_t { pub target: i32, pub timeout: i32, pub other: i32 }
        macro_rules! state_q {
            ($query:expr, $options:expr) => {{
                let options = $options;
                stated($query, options.target, options.timeout)
            }};
        }
        pub unsafe extern "C" fn take_q(o: *const q_options_t) -> i32 {
            match unsafe { o.as_ref() } { Some(o) => crate::m::state_q!(&mut 0, o), None => 0 }
        }
    """
    _, _, unread = analyse({"m.rs": macro_shape})
    assert unread == {"q_options_t.other"}, f"a macro reads what it reads off its fragment: {unread}"
    every_q = {"q_options_t.target", "q_options_t.timeout", "q_options_t.other"}
    _, _, unread = analyse({"m.rs": macro_shape.replace("state_q!(&mut 0, o)", "state_q!(o, &mut 0)")})
    assert unread == every_q, f"a fragment the transcriber reads nothing off reads nothing: {unread}"
    _, _, unread = analyse({"m.rs": macro_shape.replace("state_q!(&mut 0, o)", "state_q!(&mut 0, 1)")})
    assert unread == every_q, f"a macro not handed the struct reads nothing of it: {unread}"

    # A name a pattern of an enum's variant binds to a field of the struct's type is the struct
    # over the arm, its `as_ref()` and the methods called on it included; the variant built as a
    # value reads nothing.
    carried_shape = """
        pub struct g_options_t { pub payload: i32, pub timeout: i32, pub left: i32 }
        impl g_options_t { fn moved(&self) -> i32 { self.payload } }
        pub(crate) enum From {
            Session { on: u8, options: *mut g_options_t },
            Other { on: u8 },
        }
        pub(crate) unsafe fn order(from: From) -> i32 {
            match &from {
                From::Session { options, .. } => {
                    if let Some(options) = unsafe { options.as_ref() } {
                        options.moved() + options.timeout
                    } else {
                        0
                    }
                }
                From::Other { on } => 0,
            }
        }
        pub unsafe extern "C" fn get(options: *mut g_options_t) -> i32 {
            order(From::Session { on: 0, options })
        }
    """
    _, _, unread = analyse({"g.rs": carried_shape})
    assert unread == {"g_options_t.left"}, f"a variant's binding is the struct over its arm: {unread}"
    renamed = carried_shape.replace("From::Session { options, .. } => {", "From::Session { options: held, .. } => {")
    renamed = renamed.replace("unsafe { options.as_ref() }", "unsafe { held.as_ref() }")
    _, _, unread = analyse({"g.rs": renamed})
    assert unread == {"g_options_t.left"}, f"a binding renamed in the pattern is the struct too: {unread}"
    _, _, unread = analyse({"g.rs": carried_shape.replace("options.moved() + options.timeout", "0")})
    assert unread == {"g_options_t.payload", "g_options_t.timeout", "g_options_t.left"}, (
        f"a variant built as a value, and an arm that reads nothing, read nothing: {unread}"
    )

    # A local a pointer is cast into the struct in is the struct, and so is the `Some(x)` of a
    # local holding its `as_ref()`; a cast to another type is not.
    cast_shape = """
        pub struct c_options_t { pub x: i32, pub y: i32 }
        unsafe fn declare(options: *const c_void) -> i32 {
            let options = options.cast::<c_options_t>();
            let options = unsafe { options.as_ref() };
            match options { Some(options) => options.x, None => 0 }
        }
    """
    _, _, unread = analyse({"c.rs": cast_shape})
    assert unread == {"c_options_t.y"}, f"a local cast to the struct is the struct: {unread}"
    _, _, unread = analyse({"c.rs": cast_shape.replace("cast::<c_options_t>", "cast::<u8>")})
    assert unread == {"c_options_t.x", "c_options_t.y"}, f"a cast to another type is not: {unread}"

    # A door that hands its bytes to a body that copies them into a head it reads has read each
    # field the head reads that the two, each `#[repr(C)]`, lay alike by name and type in order,
    # and its size where the body judges it.
    head_shape = """
        #[repr(C)]
        pub struct h_options_t { pub struct_size: usize, pub links: u32, pub rule: u8 }
        #[repr(C)]
        pub struct p_options_t { pub struct_size: usize, pub links: u32 }
        #[repr(C)]
        struct Head { struct_size: usize, links: u32, rule: u8 }
        unsafe fn stated(ext: *const u8, own: usize) -> u8 {
            let code = judge_size(ext, own, 12);
            let mut head = core::mem::MaybeUninit::<Head>::zeroed();
            read_judged(ext, head.as_mut_ptr().cast::<u8>(), own, 12);
            let head = unsafe { head.assume_init() };
            head.rule + head.links as u8
        }
        pub unsafe extern "C" fn h(ext: *const h_options_t) -> u8 { stated(ext.cast(), 16) }
        pub unsafe extern "C" fn p(ext: *const p_options_t) -> u8 { stated(ext.cast(), 12) }
    """
    _, _, unread = analyse({"h.rs": head_shape})
    assert unread == set(), f"a head read is a read of what the door's struct lays alike: {unread}"
    _, _, unread = analyse({"h.rs": head_shape.replace("pub links: u32 }", "pub links: u64 }")})
    assert unread == {"p_options_t.links"}, f"a field of another type lies elsewhere: {unread}"
    _, _, unread = analyse({"h.rs": head_shape.replace("#[repr(C)]\n        struct Head", "struct Head")})
    assert unread == {"h_options_t.links", "h_options_t.rule", "p_options_t.links"}, (
        f"a head of no C layout lays nothing alike: {unread}"
    )
    _, _, unread = analyse({"h.rs": head_shape.replace("read_judged(ext, head.as_mut_ptr().cast::<u8>(), own, 12);", "")})
    assert unread == {"h_options_t.links", "h_options_t.rule", "p_options_t.links"}, (
        f"a head the bytes are not copied into reads none of them: {unread}"
    )
    _, _, unread = analyse({"h.rs": head_shape.replace("judge_size(ext, own, 12)", "judge_size(own, 12)")})
    assert unread == {"h_options_t.struct_size", "p_options_t.struct_size"}, (
        f"a size that is not judged is not read: {unread}"
    )

    # The judge, in both directions and on an unlisted field.
    structs, _, unread = analyse({"a.rs": base})
    assert judge(structs, unread, {}) == ["unread and unlisted: a_options_t.y"]
    assert judge(structs, unread, {"a_options_t.y": "r"}) == []
    assert judge(structs, unread, {"a_options_t.y": "r", "a_options_t.x": "r"}) == [
        "listed but now READ (strike the reason): a_options_t.x"
    ]
    assert judge(structs, unread, {"a_options_t.y": "r", "a_options_t.q": "r"}) == [
        "listed but no such field: a_options_t.q"
    ]

    # The reasons are bound to the pico pin, in both directions and on an unreadable pin.
    # Fake versions on purpose: a fixture that spells the live pin stops exercising its
    # claim when the pin moves.
    repo = "https://example.invalid/pico"
    assert pin_binding_findings("0.0.1", {repo: "0.0.1"}, repo) == []
    moved = pin_binding_findings("0.0.1", {repo: "0.0.2"}, repo)
    assert len(moved) == 1 and "0.0.1" in moved[0] and "0.0.2" in moved[0], moved
    assert len(pin_binding_findings("0.0.1", {}, repo)) == 1, "a pin that cannot be read binds to nothing"
    assert len(pin_binding_findings("0.0.1", {repo: ""}, repo)) == 1, "an empty pin is not a pin"
    assert urd.submodule_pins().get(PICO_REPO), "the tree must pin zenoh-pico, or the binding is vacuous"

    # Zero population is not green: the floor is what the real check tests.
    structs, fns, _ = analyse({"empty.rs": "pub fn f() {}"})
    assert structs == {} and len(structs) < MIN_STRUCTS and len(fns) < MIN_FUNCTIONS

    # The real tree clears its floors.
    real_structs, real_fns, _ = analyse(read_sources())
    assert len(real_structs) >= MIN_STRUCTS, len(real_structs)
    assert len(real_fns) >= MIN_FUNCTIONS, len(real_fns)
    _, real_doors = default_doors(real_fns)
    assert real_doors >= MIN_DEFAULT_DOORS, real_doors
    print("pico-option-field-readers: selftest OK")
    return 0


def main(argv):
    if len(argv) != 2 or argv[1] not in ("--check", "--selftest"):
        print("usage: pico_option_field_reader_gate.py --check | --selftest", file=sys.stderr)
        return 2
    return check() if argv[1] == "--check" else selftest()


if __name__ == "__main__":
    import tool_memory

    tool_memory.hold(__file__)
    sys.exit(main(sys.argv))

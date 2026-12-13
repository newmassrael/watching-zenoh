// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! `stack-frame`: no stack frame of a final MCU image may be larger than half the stack the
//! image declares for its task, and the worst chain of direct calls stays at its committed figure.
//!
//! The pre-push hook and `scripts/run-ci.sh` run this gate as `scripts/wz-verify.sh
//! stack_frame_gate`, in place of its script. The script stays for `--check`, which reads an ELF a
//! build made, and for the modules that import it (`scripts/kit-lane.sh`, `capability_cost_gate`,
//! `image_top_report`, `resource_budget_gate`, `stack_bound_gate`), until they are ported.
//!
//! The port of `scripts/lib/stack_frame_gate.py`, whose docstring states the rule. The static
//! modes (`--population`, `--selftest`, `--list`) print what the script prints; the frame reader,
//! the chain reader and both rules are ported whole, since the selftest drives them.
//!
//! Deliberate differences:
//!
//! 1. `--check KEY` is a driver: its work is `objdump -d -C` over an ELF a build made, which
//!    belongs to the lane that built it. The port answers the argument errors the script gives
//!    before it reaches the ELF (an unknown key, an image whose ELF the caller must name), and then
//!    refuses with exit 1, naming the script the lane keeps running. The task entry and the
//!    committed chain figure of each image are read only there, so they stay in the script.
//! 2. `worst_chain` visits a function's callees in address order, where the script iterates a
//!    Python `set` of addresses. The two differ only in which of two chains of the same depth is
//!    named, and only over a real disassembly, which this port does not read (difference 1).
//! 3. A number the patterns capture is read as ASCII decimal digits, or hex digits after `0x`;
//!    Python's `int` also reads the other Unicode decimal digits `\d` matches, which no objdump
//!    listing or declared stack holds. A number this cannot read is 0.

use std::collections::{BTreeSet, HashMap, HashSet};
use std::sync::LazyLock;

use wz_corpus::argparse::{Arg, Cli, Group};
use wz_corpus::ast::{C, K};
use wz_corpus::py;
use wz_corpus::pyparse;
use wz_corpus::pyre::{self, Re};

use crate::gate::{prog, Context, Gate, Origin, Reads, Report};
use crate::text::py_str_list;

/// What a run reads, which a plan keys the run by (PORTING.md, "Wiring a ported gate", 5).
pub const READS: Reads = Reads {
    graph: false,
    paths: &[
        "deploy/mcu-freertos-demo/src/main.rs",
        "deploy/mcu-freertos-demo/src/two_session/main.rs",
        "deploy/zephyr-admin-node/overlays/t2g_admin_fixed_tls.conf",
        "deploy/zephyr-admin-node/overlays/t2g_client_batching.conf",
        "deploy/zephyr-admin-node/overlays/t2g_client_fixed.conf",
        "deploy/zephyr-admin-node/overlays/t2g_client_get.conf",
        "deploy/zephyr-admin-node/overlays/t2g_client_heap.conf",
        "deploy/zephyr-admin-node/overlays/t2g_client_tls.conf",
        "deploy/zephyr-admin-node/overlays/t2g_fixed.conf",
        "deploy/zephyr-mcu-speed/prj.conf",
    ],
    env: &[],
    outside: &[],
};

/// A frame may take at most this fraction of the declared stack.
pub const BUDGET_NUM: i64 = 1;
pub const BUDGET_DEN: i64 = 2;

/// An image whose disassembly yields fewer functions with a frame than this is one this reader
/// did not understand, not one with small frames.
pub const MIN_FRAMED_FUNCTIONS: usize = 50;

/// How far the worst chain an ELF yields may be from the committed figure.
pub const PEAK_TOLERANCE: i64 = 128;

/// The name of the functions an executor calls through a function pointer.
pub const POLLED_TASK: &str = "poll_erased";

/// How many instructions of a function's start are read for its frame.
pub const PROLOGUE: usize = 14;

/// One image the gate judges: what the static modes read of the script's row. The row's task
/// entry and committed chain figure are read only by `--check`, which stays the script's
/// (difference 1), so they are not copied here, where nothing would hold them to the script's.
#[derive(Clone, Copy, Debug)]
pub struct Image {
    pub key: &'static str,
    /// Relative to the root; none where the build directory is the caller's.
    pub elf: Option<&'static str>,
    /// The file that declares the task's stack.
    pub source: &'static str,
    /// One capture group: the stack, in `unit` bytes.
    pub pattern: &'static str,
    pub unit: i64,
}

const ZEPHYR_STACK: &str = r"(?m)^CONFIG_MAIN_STACK_SIZE=(\d+)\s*$";
const FREERTOS_STACK: &str = r"const WZ_TASK_STACK_WORDS: u16 = (\d+);";

const fn zephyr(key: &'static str, source: &'static str) -> Image {
    Image {
        key,
        elf: None,
        source,
        pattern: ZEPHYR_STACK,
        unit: 1,
    }
}

/// The images, in the script's order; the script's comments give each figure's reason.
pub const IMAGES: &[Image] = &[
    Image {
        key: "frt",
        elf: Some("deploy/mcu-freertos-demo/target/thumbv7m-none-eabi/release/mcu-freertos-demo"),
        source: "deploy/mcu-freertos-demo/src/main.rs",
        pattern: FREERTOS_STACK,
        unit: 4,
    },
    Image {
        key: "frt2",
        elf: Some(
            "deploy/mcu-freertos-demo/target-two-session/thumbv7m-none-eabi/release/mcu-freertos-two-session",
        ),
        source: "deploy/mcu-freertos-demo/src/two_session/main.rs",
        pattern: FREERTOS_STACK,
        unit: 4,
    },
    zephyr("zephyr-fixed", "deploy/zephyr-admin-node/overlays/t2g_fixed.conf"),
    zephyr("zephyr-fixed-tcp", "deploy/zephyr-admin-node/overlays/t2g_fixed.conf"),
    zephyr("zephyr-client-fixed", "deploy/zephyr-admin-node/overlays/t2g_client_fixed.conf"),
    zephyr("zephyr-client-heap", "deploy/zephyr-admin-node/overlays/t2g_client_heap.conf"),
    zephyr("zephyr-client-fixed-batching", "deploy/zephyr-admin-node/overlays/t2g_client_batching.conf"),
    zephyr("zephyr-client-fixed-get", "deploy/zephyr-admin-node/overlays/t2g_client_get.conf"),
    zephyr("zephyr-client-fixed-tls", "deploy/zephyr-admin-node/overlays/t2g_client_tls.conf"),
    zephyr("zephyr-admin-fixed-tls", "deploy/zephyr-admin-node/overlays/t2g_admin_fixed_tls.conf"),
    Image {
        key: "zephyr-mcu-speed-w",
        elf: None,
        source: "deploy/zephyr-mcu-speed/prj.conf",
        pattern: ZEPHYR_STACK,
        unit: 1,
    },
];

fn re(pattern: &str) -> Re {
    Re::new(pattern, pyre::NONE)
}

/// A function name that is the end of the program (a panic).
/// A function no bound counts: a panic path, which ends in an abort and is cold.
pub(crate) static COLD: LazyLock<Re> = LazyLock::new(|| {
    re(r"panic|unwrap_failed|expect_failed|rust_begin_unwind|index_fail|slice_(?:start|end)_index")
});
static HEAD: LazyLock<Re> = LazyLock::new(|| re(r"^([0-9a-f]{8}|[0-9a-f]{16}) <(.*)>:$"));
/// An immediate as objdump prints it: decimal in Thumb code, `0x` hex in AArch64 and x86_64 code.
const NUMBER: &str = r"(0x[0-9a-f]+|\d+)";
static SUB_IMM: LazyLock<Re> = LazyLock::new(|| {
    re(&format!(
        r"\bsub(?:w|\.w)?\s+sp,\s*(?:sp,\s*)?#{NUMBER}(?:,\s*lsl\s*#(\d+))?"
    ))
});
static PUSH: LazyLock<Re> =
    LazyLock::new(|| re(r"\b(?:push|stmdb)(?:\.w)?\s+(?:sp!,\s*)?\{([^}]*)\}"));
static MOVW: LazyLock<Re> = LazyLock::new(|| re(r"\bmovw\s+(r\d+|ip),\s*#(\d+)"));
static MOVT: LazyLock<Re> = LazyLock::new(|| re(r"\bmovt\s+(r\d+|ip),\s*#(\d+)"));
static SUB_REG: LazyLock<Re> = LazyLock::new(|| re(r"\bsub(?:\.w)?\s+sp,\s*sp,\s*(r\d+|ip)"));
/// A word stored below sp with the pointer written back: it lowers sp as a push does.
static PREDEC: LazyLock<Re> = LazyLock::new(|| re(r"\bstr(?:\.w)?\s+\w+,\s*\[sp,\s*#-(\d+)\]!"));
/// AArch64: a register pair stored below sp with the pointer written back.
static PAIR_PREDEC: LazyLock<Re> =
    LazyLock::new(|| re(r"\bstp\s+\w+,\s*\w+,\s*\[sp,\s*#-(\d+)\]!"));
/// x86_64 in AT&T syntax: a register saved, sp lowered by an immediate, and the `add` of a
/// negative one (`0xff..80` as GNU objdump prints -128, `-128` as LLVM's does).
static PUSH_REG: LazyLock<Re> = LazyLock::new(|| re(r"\bpushq?\s+%\w+"));
static SUB_RSP: LazyLock<Re> = LazyLock::new(|| re(&format!(r"\bsubq?\s+\${NUMBER},\s*%rsp\b")));
static ADD_RSP: LazyLock<Re> =
    LazyLock::new(|| re(r"\baddq?\s+\$(0xf[0-9a-f]{15}|-\d+),\s*%rsp\b"));
/// The store of zero that touches each page of a probed frame; it lowers nothing.
static PROBE: LazyLock<Re> = LazyLock::new(|| re(r"\$0x0,\s*\(%rsp\)|\bstr\s+xzr,\s*\[sp\]"));
/// The limit a probe loop runs sp down to, set below sp before the loop: on x86_64 from a copy of
/// sp (`mov %rsp,%r11`, then `sub $N,%r11`), on AArch64 at once (`sub x9, sp, #N, lsl #12`).
static SP_COPY: LazyLock<Re> = LazyLock::new(|| re(r"\bmovq?\s+%rsp,\s*%(\w+)"));
static LIMIT_X86: LazyLock<Re> = LazyLock::new(|| re(&format!(r"\bsubq?\s+\${NUMBER},\s*%(\w+)")));
static LIMIT_A64: LazyLock<Re> = LazyLock::new(|| {
    re(&format!(
        r"\bsub\s+(x\d+),\s*sp,\s*#{NUMBER}(?:,\s*lsl\s*#(\d+))?"
    ))
});
/// The probe loop's branch back, which ends it.
static LOOP_BACK: LazyLock<Re> = LazyLock::new(|| re(r"\bj(?:ne|nz)\s|\bb\.ne\s"));
static CALL: LazyLock<Re> = LazyLock::new(|| re(r"\t(?:bl|b|b\.w)\t([0-9a-f]+) <"));
/// A call through a register, `blx rN` or the tail call `bx rN`; `bx lr` is a return.
/// A call through a register: a `blx`, or a `bx` to any register but `lr`.
pub(crate) const REGISTER_CALL: &str = r"bl?x(?:eq|ne|cs|hs|cc|lo|mi|pl|vs|vc|hi|ls|ge|lt|gt|le|al)?(?:\.n|\.w)?\s+(?:r\d+|sl|fp|ip)\s*$";
static INDIRECT: LazyLock<Re> = LazyLock::new(|| re(&format!(r"\t{REGISTER_CALL}")));

/// `int(text)` of the decimal digits a pattern captured (difference 3).
fn int(text: &str) -> i64 {
    text.parse().unwrap_or(0)
}

/// The first `n` characters of `s`, as Python's `s[:n]`.
fn head(s: &str, n: usize) -> &str {
    match s.char_indices().nth(n) {
        Some((at, _)) => &s[..at],
        None => s,
    }
}

/// `(frame bytes, demangled name)` for each function whose prologue lowers sp.
pub fn frames(disassembly: &str) -> Vec<(i64, String)> {
    prologue_frames(disassembly)
        .into_iter()
        .filter(|(frame, _)| *frame != 0)
        .collect()
}

/// `(frame bytes, demangled name)` for each function of a disassembly, in its order: what its
/// prologue lowers sp by, 0 where it lowers none.
pub fn prologue_frames(disassembly: &str) -> Vec<(i64, String)> {
    let lines = py::splitlines(disassembly);
    let mut found = Vec::new();
    let mut i = 0;
    while i < lines.len() {
        let Some(head) = HEAD.match_(lines[i]) else {
            i += 1;
            continue;
        };
        let mut frame = 0i64;
        let mut regs: HashMap<&str, i64> = HashMap::new();
        let mut sp_copy: Option<&str> = None;
        let mut probing = false;
        let mut seen = 0;
        let mut j = i + 1;
        while j < lines.len() && HEAD.match_(lines[j]).is_none() && seen < PROLOGUE {
            let line = lines[j];
            j += 1;
            if !line.contains('\t') || PROBE.search(line).is_some() {
                continue;
            }
            seen += 1;
            if probing {
                probing = LOOP_BACK.search(line).is_none();
                continue;
            }
            if let Some(push) = PUSH.search(line) {
                let pushed = push.g(1).split(',').filter(|r| !py::strip(r).is_empty());
                frame += 4 * pushed.count() as i64;
            }
            if let Some(predec) = PREDEC.search(line) {
                frame += int(predec.g(1));
            }
            if let Some(sub) = SUB_IMM.search(line) {
                frame += number(sub.g(1), sub.get(2));
            }
            if let Some(pair) = PAIR_PREDEC.search(line) {
                frame += int(pair.g(1));
            }
            if PUSH_REG.search(line).is_some() {
                frame += 8;
            }
            if let Some(sub) = SUB_RSP.search(line) {
                frame += number(sub.g(1), None);
            }
            if let Some(add) = ADD_RSP.search(line) {
                frame += lowered_by_add(add.g(1));
            }
            if let Some(copy) = SP_COPY.search(line) {
                sp_copy = Some(copy.g(1));
            }
            if let Some(limit) = LIMIT_X86
                .search(line)
                .filter(|limit| Some(limit.g(2)) == sp_copy)
            {
                frame += number(limit.g(1), None);
                probing = true;
            }
            if let Some(limit) = LIMIT_A64.search(line) {
                frame += number(limit.g(2), limit.get(3));
                probing = true;
            }
            if let Some(movw) = MOVW.search(line) {
                regs.insert(movw.g(1), int(movw.g(2)));
            }
            if let Some(movt) = MOVT.search(line) {
                if let Some(low) = regs.get(movt.g(1)).copied() {
                    regs.insert(movt.g(1), (int(movt.g(2)) << 16) | (low & 0xFFFF));
                }
            }
            if let Some(sub_reg) = SUB_REG.search(line) {
                if let Some(value) = regs.get(sub_reg.g(1)) {
                    frame += value;
                }
            }
        }
        found.push((frame, head.g(2).to_string()));
        i = j;
    }
    found
}

/// An immediate a pattern captured, shifted left by AArch64's `lsl` where one was (difference 3).
fn number(text: &str, shift: Option<&str>) -> i64 {
    let value = match text.strip_prefix("0x") {
        Some(hex) => i64::from_str_radix(hex, 16).unwrap_or(0),
        None => int(text),
    };
    match shift {
        Some(by) => u32::try_from(int(by))
            .ok()
            .and_then(|by| value.checked_shl(by))
            .unwrap_or(0),
        None => value,
    }
}

/// What the `add` of a negative immediate to sp lowers it by: the immediate as LLVM's objdump
/// prints it (`-128`), or its 64-bit two's complement as GNU objdump does.
fn lowered_by_add(raw: &str) -> i64 {
    match raw.strip_prefix("0x") {
        Some(hex) => u64::from_str_radix(hex, 16).map_or(0, |v| v.wrapping_neg() as i64),
        None => -int(raw),
    }
}

/// The deepest chain of direct calls the reader could follow.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Chain {
    /// Bytes: the sum of the frames along it.
    pub total: i64,
    /// `(frame, name)` from the root down.
    pub path: Vec<(i64, String)>,
    /// Call sites through a register in the functions on the path.
    pub indirect: usize,
}

/// Python's `bisect.bisect_right`, over a list it may not find sorted.
fn bisect_right(a: &[i64], x: i64) -> usize {
    let (mut lo, mut hi) = (0, a.len());
    while lo < hi {
        let mid = (lo + hi) / 2;
        if x < a[mid] {
            hi = mid;
        } else {
            lo = mid + 1;
        }
    }
    lo
}

/// The call graph of one disassembly, by function start.
struct Graph {
    frame_of: HashMap<i64, i64>,
    edges: HashMap<i64, BTreeSet<i64>>,
    cold: HashSet<i64>,
    memo: HashMap<i64, (i64, Vec<i64>)>,
    on_path: HashSet<i64>,
}

impl Graph {
    fn deepest(&mut self, s: i64) -> (i64, Vec<i64>) {
        if let Some(found) = self.memo.get(&s) {
            return found.clone();
        }
        if self.on_path.contains(&s) {
            return (0, Vec::new());
        }
        self.on_path.insert(s);
        let mut best: (i64, Vec<i64>) = (0, Vec::new());
        let targets: Vec<i64> = self.edges.get(&s).into_iter().flatten().copied().collect();
        for t in targets {
            if !self.cold.contains(&t) {
                let below = self.deepest(t);
                if below.0 > best.0 {
                    best = below;
                }
            }
        }
        self.on_path.remove(&s);
        let mut path = vec![s];
        path.extend(best.1);
        let found = (self.frame_of[&s] + best.0, path);
        self.memo.insert(s, found.clone());
        found
    }
}

/// The deepest chain of direct calls under the thread's entry, in bytes; none when no function
/// with a frame names the entry. A [`POLLED_TASK`] function is a root of its own below the
/// entry's frame, and an edge into a function that ends the program is not followed.
pub fn worst_chain(disassembly: &str, entry: &str) -> Option<Chain> {
    let mut blocks: Vec<(i64, String, Vec<&str>)> = Vec::new();
    for line in py::splitlines(disassembly) {
        if let Some(head) = HEAD.match_(line) {
            let start = i64::from_str_radix(head.g(1), 16).unwrap_or(0);
            blocks.push((start, head.g(2).to_string(), vec![line]));
        } else if let Some(last) = blocks.last_mut() {
            last.2.push(line);
        }
    }
    let starts: Vec<i64> = blocks.iter().map(|b| b.0).collect();
    let mut frame_of = HashMap::new();
    let mut edges = HashMap::new();
    let mut indirect = HashMap::new();
    for (start, _, lines) in &blocks {
        let found = frames(&lines.join("\n"));
        frame_of.insert(*start, found.first().map_or(0, |f| f.0));
        let mut targets = BTreeSet::new();
        for line in &lines[1..] {
            if let Some(call) = CALL.search(line) {
                let address = i64::from_str_radix(call.g(1), 16).unwrap_or(0);
                let at = bisect_right(&starts, address);
                if at > 0 && starts[at - 1] != *start {
                    targets.insert(starts[at - 1]);
                }
            }
        }
        edges.insert(*start, targets);
        let calls = lines[1..].iter().filter(|l| INDIRECT.is_match(l)).count();
        indirect.insert(*start, calls);
    }
    // `{start: name}`: a start listed twice keeps its first place and its last name.
    let mut name_of: Vec<(i64, String)> = Vec::new();
    for (start, name, _) in &blocks {
        match name_of.iter_mut().find(|(s, _)| s == start) {
            Some(slot) => slot.1 = name.clone(),
            None => name_of.push((*start, name.clone())),
        }
    }
    let cold = name_of
        .iter()
        .filter(|(_, n)| COLD.is_match(n))
        .map(|(s, _)| *s)
        .collect();
    let mut graph = Graph {
        frame_of,
        edges,
        cold,
        memo: HashMap::new(),
        on_path: HashSet::new(),
    };
    let entries: Vec<i64> = name_of
        .iter()
        .filter(|(s, n)| n.contains(entry) && graph.frame_of[s] > 0)
        .map(|(s, _)| *s)
        .collect();
    // `max` keeps the first of equal frames.
    let mut root = *entries.first()?;
    for s in &entries {
        if graph.frame_of[s] > graph.frame_of[&root] {
            root = *s;
        }
    }
    let (mut total, mut path) = graph.deepest(root);
    for (s, n) in &name_of {
        if n.contains(POLLED_TASK) && graph.frame_of[s] > 0 {
            let (below_total, below_path) = graph.deepest(*s);
            if graph.frame_of[&root] + below_total > total {
                total = graph.frame_of[&root] + below_total;
                path = std::iter::once(root).chain(below_path).collect();
            }
        }
    }
    let name = |s: &i64| {
        name_of
            .iter()
            .find(|(start, _)| start == s)
            .map(|(_, n)| n.clone())
            .unwrap_or_default()
    };
    Some(Chain {
        total,
        path: path.iter().map(|s| (graph.frame_of[s], name(s))).collect(),
        indirect: path.iter().map(|s| indirect[s]).sum(),
    })
}

/// The rule over a worst chain: it fits the declared stack, and it has not moved unseen.
pub fn judge_chain(
    key: &str,
    stack: i64,
    chain: Option<&Chain>,
    committed: Option<i64>,
) -> (bool, Vec<String>) {
    let Some(chain) = chain else {
        return (
            false,
            vec![format!(
                "stack-chain: FAIL {key}: no function with a frame names the task's entry"
            )],
        );
    };
    let mut ok = true;
    let mut lines = Vec::new();
    if chain.total > stack {
        lines.push(format!(
            "stack-chain: FAIL {key}: the worst chain of direct calls is {} bytes, over the \
             {stack}-byte stack",
            chain.total
        ));
        ok = false;
    }
    match committed {
        None => lines.push(format!(
            "stack-chain: {key}: no figure is committed for this image; the chain reads {} bytes \
             (commit it as `peak` with the reason it is what it is)",
            chain.total
        )),
        Some(committed) if (chain.total - committed).abs() > PEAK_TOLERANCE => {
            lines.push(format!(
                "stack-chain: FAIL {key}: the worst chain of direct calls is {} bytes, the committed \
                 figure is {committed} (tolerance {PEAK_TOLERANCE}); a change moved the stack, so \
                 commit the new figure with the reason",
                chain.total
            ));
            ok = false;
        }
        Some(_) => {}
    }
    let committed_said = committed.map_or_else(String::new, |c| format!(", committed {c}"));
    lines.push(format!(
        "stack-chain: {} {key}: worst chain {} bytes over {} frame(s) against a {stack}-byte \
         stack{committed_said}; {} call(s) through a register on the path are not followed",
        if ok { "OK" } else { "FAIL" },
        chain.total,
        chain.path.len(),
        chain.indirect
    ));
    let shown = if ok {
        &chain.path[..chain.path.len().min(6)]
    } else {
        &chain.path[..]
    };
    for (frame, name) in shown {
        let name = if ok { head(name, 100) } else { name.as_str() };
        lines.push(format!("stack-chain:   +{frame:5} {name}"));
    }
    (ok, lines)
}

/// The rule over a list of frames: `(ok, report lines)`.
pub fn judge(key: &str, stack: i64, entry: &str, found: &[(i64, String)]) -> (bool, Vec<String>) {
    let budget = (stack * BUDGET_NUM).div_euclid(BUDGET_DEN);
    let mut lines = Vec::new();
    let mut ok = true;
    if found.len() < MIN_FRAMED_FUNCTIONS {
        lines.push(format!(
            "stack-frame: FAIL {key}: {} function(s) with a frame (need {MIN_FRAMED_FUNCTIONS}); \
             the disassembly was not understood, which is not the same as small frames",
            found.len()
        ));
        return (false, lines);
    }
    let entries: Vec<&(i64, String)> = found.iter().filter(|f| f.1.contains(entry)).collect();
    if entries.is_empty() {
        lines.push(format!(
            "stack-frame: FAIL {key}: no function named `{entry}` has a frame, so the task's own \
             frame was not judged"
        ));
        ok = false;
    }
    let mut ranked: Vec<&(i64, String)> = found.iter().collect();
    ranked.sort_by(|a, b| b.cmp(a));
    let (biggest, name) = ranked[0];
    for (frame, fname) in ranked.iter().filter(|f| f.0 > budget) {
        lines.push(format!(
            "stack-frame: FAIL {key}: a frame of {frame} bytes ({}) is over the budget {budget} \
             bytes, half of the {stack}-byte task stack",
            head(fname, 120)
        ));
        ok = false;
    }
    let entry_said = entries
        .iter()
        .map(|e| e.0)
        .max()
        .map_or_else(String::new, |most| format!("; task entry {most} bytes"));
    lines.push(format!(
        "stack-frame: {} {key}: largest frame {biggest} bytes ({}) against a {stack}-byte stack, \
         budget {budget}{entry_said}; {} function(s) with a frame",
        if ok { "OK" } else { "FAIL" },
        head(name, 90),
        found.len()
    ));
    (ok, lines)
}

/// The image's task stack in bytes, read from its source; the message the script exits with
/// when it is not found once.
pub fn declared_stack(image: &Image, cx: &Context) -> Result<i64, String> {
    let corpus = cx.corpus().map_err(|e| format!("stack-frame: {e}"))?;
    let text = match corpus.text(image.source) {
        Ok(Some(text)) => text,
        Ok(None) => {
            return Err(format!(
                "stack-frame: {}: {} is not a file",
                image.key, image.source
            ))
        }
        Err(e) => return Err(format!("stack-frame: {e}")),
    };
    let found = Re::new(image.pattern, pyre::NONE).findall(text);
    if found.len() != 1 {
        return Err(format!(
            "stack-frame: {}: {} declares the task stack {} times by `{}`, and the gate reads it \
             once",
            image.key,
            image.source,
            found.len(),
            image.pattern
        ));
    }
    let stack = int(&found[0]) * image.unit;
    if stack <= 0 {
        return Err(format!(
            "stack-frame: {}: the declared stack is {stack} bytes",
            image.key
        ));
    }
    Ok(stack)
}

/// The committed worst chain of each image of the script's `IMAGES`, in its order: `(key, peak)`,
/// the peak none where no figure is committed. Read from the script's own syntax, the place a
/// reading is committed with its reason, so no second copy of the figures can drift from it.
pub(crate) fn committed_peaks(source: &str) -> Result<Vec<(String, Option<i64>)>, String> {
    let tree = pyparse::parse(source).map_err(|e| format!("the script does not parse ({e})"))?;
    let mut found = None;
    for &node in tree.body() {
        let (targets, value) = match tree.kind(node) {
            K::Assign { targets, value } => (targets.clone(), Some(*value)),
            K::AnnAssign { target, value, .. } => (vec![*target], *value),
            _ => continue,
        };
        if targets.iter().any(|&t| tree.name_id(t) == Some("IMAGES")) {
            found = value;
        }
    }
    let Some(value) = found else {
        return Err("the script assigns no IMAGES at module level".to_string());
    };
    let (K::Tuple { elts, .. } | K::List { elts, .. }) = tree.kind(value) else {
        return Err("IMAGES is not a tuple literal".to_string());
    };
    let mut out = Vec::new();
    for &image in elts {
        let K::Call { keywords, .. } = tree.kind(image) else {
            return Err("an entry of IMAGES is not a call".to_string());
        };
        let (mut key, mut peak) = (None, None);
        for &keyword in keywords {
            let K::Keyword {
                arg: Some(arg),
                value,
            } = tree.kind(keyword)
            else {
                continue;
            };
            match (arg.as_str(), tree.kind(*value)) {
                ("key", K::Constant(C::Str(s))) => key = Some(s.clone()),
                ("peak", K::Constant(C::Int(Some(n)))) => {
                    peak =
                        Some(i64::try_from(*n).map_err(|_| "a peak is past 64 bits".to_string())?)
                }
                ("peak", K::Constant(C::None)) => {}
                ("key" | "peak", _) => {
                    return Err(format!("an entry of IMAGES gives `{arg}` as no literal"))
                }
                _ => {}
            }
        }
        let Some(key) = key else {
            return Err("an entry of IMAGES names no key".to_string());
        };
        out.push((key, peak));
    }
    Ok(out)
}

/// `--population`: every image's declared stack, read once.
pub fn population(cx: &Context) -> Report {
    let mut report = Report::default();
    for image in IMAGES {
        match declared_stack(image, cx) {
            Ok(stack) => report.out(format!(
                "stack-frame: {}: declared stack {stack} bytes ({})",
                image.key, image.source
            )),
            Err(message) => {
                report.err(message);
                report.code = 1;
                return report;
            }
        }
    }
    report.out(format!(
        "stack-frame: population OK -- {} image(s), each stack read once from its source",
        IMAGES.len()
    ));
    report
}

/// `--check KEY` up to the ELF, which is the driver's (difference 1).
fn check(key: &str, elf: Option<&str>) -> Report {
    let Some(image) = IMAGES.iter().find(|i| i.key == key) else {
        let keys: Vec<&str> = IMAGES.iter().map(|i| i.key).collect();
        return Report::refused(format!(
            "stack-frame: unknown image `{key}` (have {})",
            py_str_list(&keys)
        ));
    };
    if image.elf.is_none() && elf.is_none_or(str::is_empty) {
        return Report::refused(format!(
            "stack-frame: {key}: its ELF is built where the caller says; pass --elf"
        ));
    }
    Report::refused(format!(
        "stack-frame: {key}: --check reads a built ELF through objdump, the work of the lane that \
         built it; run scripts/lib/stack_frame_gate.py --check {key} there"
    ))
}

/// A prologue of each shape the reader knows, as `objdump -d` prints it.
const FIXTURE: &str = "\
00001000 <big_sub_w>:
    1000:\te92d 4ff0 \tstmdb\tsp!, {r4, r5, r6, r7, r8, r9, sl, fp, lr}
    1004:\tf5ad 6d80 \tsub.w\tsp, sp, #1024\t@ 0x400
    1008:\t4770      \tbx\tlr

00002000 <movw_movt_sub>:
    2000:\tb5f0      \tpush\t{r4, r5, r6, r7, lr}
    2002:\tf24 0c40 \tmovw\tip, #16448\t@ 0x4040
    2006:\tf2c0 0c01 \tmovt\tip, #1
    200a:\tebad 0d0c \tsub.w\tsp, sp, ip
    200e:\t4770      \tbx\tlr

00003000 <small_sub>:
    3000:\tb580      \tpush\t{r7, lr}
    3002:\tb082      \tsub\tsp, #8
    3004:\t4770      \tbx\tlr

00004000 <no_frame>:
    4000:\t4770      \tbx\tlr

00006000 <aligned_push>:
    6000:\tb5f0      \tpush\t{r4, r5, r6, r7, lr}
    6002:\taf03      \tadd\tr7, sp, #12
    6004:\tf84d bd04 \tstr.w\tfp, [sp, #-4]!
    6008:\tbdf0      \tpop\t{r4, r5, r6, r7, pc}
";

/// The prologues of a host library, as GNU objdump prints them: x86_64 in AT&T syntax, AArch64.
const HOST_FIXTURE: &str = "\
0000000000010000 <x86_pushes_and_sub>:
   10000:\t55                   \tpush   %rbp
   10001:\t41 57                \tpush   %r15
   10003:\t53                   \tpush   %rbx
   10004:\t48 81 ec 98 15 00 00 \tsub    $0x1598,%rsp
   1000b:\tc3                   \tret

0000000000011000 <x86_unrolled_probes>:
   11000:\t55                   \tpush   %rbp
   11001:\t41 57                \tpush   %r15
   11003:\t41 56                \tpush   %r14
   11005:\t41 55                \tpush   %r13
   11007:\t41 54                \tpush   %r12
   11009:\t53                   \tpush   %rbx
   1100a:\t48 81 ec 00 10 00 00 \tsub    $0x1000,%rsp
   11011:\t48 c7 04 24 00 00 00 \tmovq   $0x0,(%rsp)
   11019:\t48 81 ec 00 10 00 00 \tsub    $0x1000,%rsp
   11020:\t48 c7 04 24 00 00 00 \tmovq   $0x0,(%rsp)
   11028:\t48 81 ec 00 10 00 00 \tsub    $0x1000,%rsp
   1102f:\t48 c7 04 24 00 00 00 \tmovq   $0x0,(%rsp)
   11037:\t48 81 ec 00 10 00 00 \tsub    $0x1000,%rsp
   1103e:\t48 c7 04 24 00 00 00 \tmovq   $0x0,(%rsp)
   11046:\t48 81 ec 68 24 00 00 \tsub    $0x2468,%rsp
   1104d:\tc3                   \tret

0000000000012000 <x86_probe_loop>:
   12000:\t49 89 e3             \tmov    %rsp,%r11
   12003:\t49 81 eb 00 90 00 00 \tsub    $0x9000,%r11
   1200a:\t48 81 ec 00 10 00 00 \tsub    $0x1000,%rsp
   12011:\t48 c7 04 24 00 00 00 \tmovq   $0x0,(%rsp)
   12019:\t4c 39 dc             \tcmp    %r11,%rsp
   1201c:\t75 ec                \tjne    1200a <x86_probe_loop+0xa>
   1201e:\t48 81 ec e8 01 00 00 \tsub    $0x1e8,%rsp
   12025:\tc3                   \tret

0000000000013000 <x86_add_of_minus_128>:
   13000:\t53                   \tpush   %rbx
   13001:\t48 83 c4 80          \tadd    $0xffffffffffffff80,%rsp
   13005:\tc3                   \tret

0000000000014000 <x86_no_frame>:
   14000:\t49 89 fb             \tmov    %rdi,%r11
   14003:\t49 83 eb 01          \tsub    $0x1,%r11
   14007:\tc3                   \tret

0000000000020000 <a64_pair_and_sub>:
   20000:\ta9bf7bfd \tstp\tx29, x30, [sp, #-16]!
   20004:\t910003fd \tmov\tx29, sp
   20008:\td10c03ff \tsub\tsp, sp, #0x300
   2000c:\td65f03c0 \tret

0000000000021000 <a64_shifted_sub>:
   21000:\ta9be7bfd \tstp\tx29, x30, [sp, #-32]!
   21004:\tf9000bf3 \tstr\tx19, [sp, #16]
   21008:\td1400bff \tsub\tsp, sp, #0x2, lsl #12
   2100c:\tf90003ff \tstr\txzr, [sp]
   21010:\td111c3ff \tsub\tsp, sp, #0x470
   21014:\td65f03c0 \tret

0000000000022000 <a64_probe_loop>:
   22000:\ta9bf7bfd \tstp\tx29, x30, [sp, #-16]!
   22004:\td14027e9 \tsub\tx9, sp, #0x9, lsl #12
   22008:\td14007ff \tsub\tsp, sp, #0x1, lsl #12
   2200c:\teb2963ff \tcmp\tsp, x9
   22010:\tf90003ff \tstr\txzr, [sp]
   22014:\t54ffffa1 \tb.ne\t22008 <a64_probe_loop+0x8>
   22018:\td10783ff \tsub\tsp, sp, #0x1e0
   2201c:\td65f03c0 \tret
";

/// A small program as `objdump -d -C` prints it: `entry` (frame 24) calls `mid` (frame 40, which
/// calls `leaf`, frame 16), calls a panic (frame 520) and makes one call through a register;
/// `poll_erased::<task>` (frame 72) is called by nothing and calls `leaf`.
const CHAIN_FIXTURE: &str = "\
00001000 <entry>:
    1000:\tb580      \tpush\t{r7, lr}
    1002:\tb084      \tsub\tsp, #16
    1004:\tf000 f8fc \tbl\t2000 <mid>
    1008:\tf000 f8fc \tbl\t4000 <std::panicking::panic_fmt>
    100c:\t4790      \tblx\tr2
    100e:\tbd80      \tpop\t{r7, pc}

00002000 <mid>:
    2000:\tb580      \tpush\t{r7, lr}
    2002:\tb08a      \tsub\tsp, #32
    2004:\tf000 f8fc \tbl\t3000 <leaf>
    2008:\tbd80      \tpop\t{r7, pc}

00003000 <leaf>:
    3000:\tb580      \tpush\t{r7, lr}
    3002:\tb082      \tsub\tsp, #8
    3004:\tbd80      \tpop\t{r7, pc}

00004000 <std::panicking::panic_fmt>:
    4000:\tb580      \tpush\t{r7, lr}
    4002:\tf5ad 7d00 \tsub.w\tsp, sp, #512
    4006:\tbd80      \tpop\t{r7, pc}

00005000 <executor::poll_erased::<task>>:
    5000:\tb580      \tpush\t{r7, lr}
    5002:\tb090      \tsub\tsp, #64
    5004:\tf000 f8fc \tbl\t3000 <leaf>
    5008:\tbd80      \tpop\t{r7, pc}
";

/// A value an expectation of the selftest compares, printed as Python's `repr` prints it.
#[derive(PartialEq, Eq)]
enum Seen {
    Int(Option<i64>),
    Bool(bool),
    Names(Vec<String>),
}

impl Seen {
    fn repr(&self) -> String {
        match self {
            Seen::Int(Some(n)) => n.to_string(),
            Seen::Int(None) => "None".to_string(),
            Seen::Bool(true) => "True".to_string(),
            Seen::Bool(false) => "False".to_string(),
            Seen::Names(names) => py_str_list(names),
        }
    }
}

/// The selftest's expectations, in its order; a failure names the label, what was got and what
/// was wanted.
fn selftest_failures() -> Vec<String> {
    let mut failures = Vec::new();
    let mut expect = |label: &str, got: Seen, want: Seen| {
        if got != want {
            failures.push(format!("{label}: got {}, want {}", got.repr(), want.repr()));
        }
    };
    let read: HashMap<String, i64> = frames(FIXTURE)
        .into_iter()
        .map(|(frame, name)| (name, frame))
        .collect();
    let read_of = |name: &str| Seen::Int(read.get(name).copied());
    expect(
        "sub.w after a nine-register push",
        read_of("big_sub_w"),
        Seen::Int(Some(36 + 1024)),
    );
    expect(
        "movw/movt behind sub sp, sp, ip",
        read_of("movw_movt_sub"),
        Seen::Int(Some(20 + 65536 + 16448)),
    );
    expect("a small sub", read_of("small_sub"), Seen::Int(Some(8 + 8)));
    expect(
        "a function with no frame is absent",
        Seen::Bool(read.contains_key("no_frame")),
        Seen::Bool(false),
    );
    expect(
        "a word stored below sp with write-back is a frame word",
        read_of("aligned_push"),
        Seen::Int(Some(20 + 4)),
    );
    let host: HashMap<String, i64> = prologue_frames(HOST_FIXTURE)
        .into_iter()
        .map(|(frame, name)| (name, frame))
        .collect();
    let host_of = |name: &str| Seen::Int(host.get(name).copied());
    expect(
        "x86_64: three pushes and a sub",
        host_of("x86_pushes_and_sub"),
        Seen::Int(Some(24 + 0x1598)),
    );
    expect(
        "x86_64: four unrolled probes past six pushes, the last sub still read",
        host_of("x86_unrolled_probes"),
        Seen::Int(Some(48 + 4 * 4096 + 0x2468)),
    );
    expect(
        "x86_64: a probe loop takes its limit, not its page again",
        host_of("x86_probe_loop"),
        Seen::Int(Some(0x9000 + 0x1E8)),
    );
    expect(
        "x86_64: the add of -128",
        host_of("x86_add_of_minus_128"),
        Seen::Int(Some(8 + 128)),
    );
    expect(
        "x86_64: a register sub not from sp is no frame",
        host_of("x86_no_frame"),
        Seen::Int(Some(0)),
    );
    expect(
        "aarch64: a pair written back and a sub",
        host_of("a64_pair_and_sub"),
        Seen::Int(Some(16 + 0x300)),
    );
    expect(
        "aarch64: a shifted sub past a probe",
        host_of("a64_shifted_sub"),
        Seen::Int(Some(32 + 0x2000 + 0x470)),
    );
    expect(
        "aarch64: a probe loop takes its limit, not its page again",
        host_of("a64_probe_loop"),
        Seen::Int(Some(16 + 0x9000 + 0x1E0)),
    );
    expect(
        "a function with no frame is absent from frames",
        Seen::Bool(
            frames(HOST_FIXTURE)
                .iter()
                .any(|(_, name)| name == "x86_no_frame"),
        ),
        Seen::Bool(false),
    );

    let many: Vec<(i64, String)> = (0..MIN_FRAMED_FUNCTIONS)
        .map(|i| (100, format!("f{i}")))
        .collect();
    let with = |frame: i64, name: &str| {
        let mut all = many.clone();
        all.push((frame, name.to_string()));
        all
    };
    let (ok, _) = judge("t", 16384, "f0", &with(4816, "task_entry"));
    expect(
        "a frame at 29 percent of the stack passes",
        Seen::Bool(ok),
        Seen::Bool(true),
    );
    let (ok, report) = judge("t", 16384, "task_entry", &with(28056, "task_entry"));
    expect(
        "the Round 3318 frame (28056 on 16384) fails",
        Seen::Bool(ok),
        Seen::Bool(false),
    );
    expect(
        "the failing frame is named",
        Seen::Bool(report.iter().any(|l| l.contains("28056"))),
        Seen::Bool(true),
    );
    let (ok, _) = judge("t", 16384, "task_entry", &with(8192, "task_entry"));
    expect(
        "a frame at exactly half passes",
        Seen::Bool(ok),
        Seen::Bool(true),
    );
    let (ok, _) = judge("t", 16384, "task_entry", &with(8193, "task_entry"));
    expect(
        "a frame one byte over half fails",
        Seen::Bool(ok),
        Seen::Bool(false),
    );
    let (ok, report) = judge("t", 16384, "wz_task", &many);
    expect(
        "a task entry that has no frame fails",
        Seen::Bool(ok),
        Seen::Bool(false),
    );
    expect(
        "and says so",
        Seen::Bool(report.iter().any(|l| l.contains("no function named"))),
        Seen::Bool(true),
    );
    let (ok, report) = judge("t", 16384, "f0", &many[..3]);
    expect(
        "an image with almost no frames is refused",
        Seen::Bool(ok),
        Seen::Bool(false),
    );
    expect(
        "and not read as small frames",
        Seen::Bool(report.iter().any(|l| l.contains("not understood"))),
        Seen::Bool(true),
    );

    let chain = worst_chain(CHAIN_FIXTURE, "entry");
    expect(
        "the fixture has a chain",
        Seen::Bool(chain.is_some()),
        Seen::Bool(true),
    );
    if let Some(chain) = &chain {
        expect(
            "the polled task below the entry's frame is the worst chain (24 + 72 + 16)",
            Seen::Int(Some(chain.total)),
            Seen::Int(Some(112)),
        );
        expect(
            "and the path names the task, not the direct callee",
            Seen::Names(chain.path.iter().map(|(_, n)| n.clone()).collect()),
            Seen::Names(
                ["entry", "executor::poll_erased::<task>", "leaf"]
                    .map(String::from)
                    .to_vec(),
            ),
        );
        expect(
            "a call through a register on the path is counted",
            Seen::Int(Some(chain.indirect as i64)),
            Seen::Int(Some(1)),
        );
        let (ok, _) = judge_chain("t", 4096, Some(chain), Some(112));
        expect(
            "a chain at its committed figure fits",
            Seen::Bool(ok),
            Seen::Bool(true),
        );
        let (ok, _) = judge_chain("t", 4096, Some(chain), Some(112 + PEAK_TOLERANCE));
        expect(
            "a figure within the tolerance fits",
            Seen::Bool(ok),
            Seen::Bool(true),
        );
        let (ok, report) = judge_chain("t", 4096, Some(chain), Some(112 + PEAK_TOLERANCE + 1));
        expect(
            "a figure one byte past the tolerance is a finding",
            Seen::Bool(ok),
            Seen::Bool(false),
        );
        expect(
            "and says to commit the new one",
            Seen::Bool(report.iter().any(|l| l.contains("commit"))),
            Seen::Bool(true),
        );
        let (ok, _) = judge_chain("t", 111, Some(chain), Some(112));
        expect(
            "a chain over the stack fails",
            Seen::Bool(ok),
            Seen::Bool(false),
        );
        let (ok, _) = judge_chain("t", 4096, Some(chain), None);
        expect(
            "an image with no committed figure is reported and passes",
            Seen::Bool(ok),
            Seen::Bool(true),
        );
    }
    let missing = worst_chain(CHAIN_FIXTURE, "no_such_entry");
    let (ok, _) = judge_chain("t", 4096, missing.as_ref(), Some(112));
    expect(
        "an entry with no frame is refused",
        Seen::Bool(ok),
        Seen::Bool(false),
    );
    failures
}

const CLI: Cli = Cli::new(&[
    Arg::value(&["--check"], "check")
        .metavar("KEY")
        .help("judge one built image"),
    Arg::flag(&["--population"], "population").help("read every declared stack"),
    Arg::flag(&["--selftest"], "selftest").help("drive the reader and the rule"),
    Arg::flag(&["--list"], "list").help("print the image keys"),
    Arg::value(&["--elf"], "elf")
        .help("the built ELF, for an image whose build dir is the caller's"),
    Arg::value(&["--objdump"], "objdump").help("the objdump of the toolchain that linked the ELF"),
])
.description("R3320 (no register item) -- no stack frame of a final MCU image may be larger")
.groups(&[Group {
    dests: &["check", "population", "selftest", "list"],
    required: true,
}]);

/// The gate.
pub struct StackFrame;

/// The gate, as the registry finds it.
pub const GATE: &dyn Gate = &StackFrame;

impl Gate for StackFrame {
    fn origin(&self) -> Origin {
        Origin::Script("scripts/lib/stack_frame_gate.py")
    }

    fn wired(&self) -> bool {
        true
    }

    fn reads(&self) -> Option<Reads> {
        Some(READS)
    }

    /// The static lane runs `--population`; `--check KEY` judges a built image.
    fn check_args(&self) -> &'static [&'static str] {
        &["--population"]
    }

    fn lists(&self) -> bool {
        true
    }

    fn check(&self, cx: &Context) -> Report {
        population(cx)
    }

    fn selftest(&self, _cx: &Context) -> Report {
        let failures = selftest_failures();
        let mut report = Report::default();
        if failures.is_empty() {
            report.out(
                "stack-frame: selftest OK -- reads a nine-register push with a large sub.w, the \
                 movw/movt pair behind a register sub, a small sub, and a function with no frame; \
                 refuses the Round 3318 frame, a frame one byte over half, a task entry without a \
                 frame and an image with almost none, past two clean controls (4,816 bytes on \
                 16 KiB, and exactly half); follows a chain through a polled task past a panic, \
                 counts a call through a register, and refuses a chain over the stack and a figure \
                 past the tolerance; reads x86_64's pushes, subs, unrolled probes, probe loop and add \
                 of -128, and aarch64's written-back pair, shifted sub and probe loop",
            );
        } else {
            report.code = 1;
            for failure in failures {
                report.out(format!("stack-frame: selftest FAIL -- {failure}"));
            }
        }
        report
    }

    fn list(&self, _cx: &Context, _which: &str) -> Report {
        let mut report = Report::default();
        for image in IMAGES {
            report.out(image.key);
        }
        report
    }

    fn main(&self, cx: &Context, argv: &[String]) -> Report {
        let prog = prog(self);
        let args = match CLI.parse(prog, argv) {
            Ok(args) => args,
            Err(stop) => return stop.into(),
        };
        if args.flag("list") {
            return self.list(cx, "");
        }
        if args.flag("selftest") {
            return self.selftest(cx);
        }
        if args.flag("population") {
            return population(cx);
        }
        check(args.value("check").unwrap_or(""), args.value("elf"))
    }

    fn cli(&self) -> Cli {
        CLI
    }
}

#[cfg(test)]
mod tests {
    use super::{
        check, frames, judge, judge_chain, prologue_frames, selftest_failures, worst_chain,
        CHAIN_FIXTURE, CLI, FIXTURE, HOST_FIXTURE, IMAGES, MIN_FRAMED_FUNCTIONS, PEAK_TOLERANCE,
    };
    use std::collections::HashMap;

    #[test]
    fn the_gate_is_wired_so_parity_has_no_script_to_compare() {
        assert!(super::GATE.wired());
        assert_eq!(super::GATE.name(), "stack_frame_gate");
    }

    fn argv(args: &[&str]) -> Vec<String> {
        args.iter().map(|a| a.to_string()).collect()
    }

    fn error(args: &[&str]) -> String {
        match CLI.parse("p.py", &argv(args)) {
            Err(stop) => stop
                .stderr
                .trim_end()
                .rsplit_once("p.py: error: ")
                .map_or(String::new(), |(_, message)| message.to_string()),
            Ok(_) => panic!("{args:?} parses"),
        }
    }

    #[test]
    fn stack_frame_gate_selftest_holds() {
        assert_eq!(selftest_failures(), Vec::<String>::new());
    }

    #[test]
    fn stack_frame_gate_reads_each_prologue_shape() {
        let read: HashMap<String, i64> = frames(FIXTURE).into_iter().map(|(f, n)| (n, f)).collect();
        assert_eq!(read.get("big_sub_w"), Some(&(36 + 1024)));
        assert_eq!(read.get("movw_movt_sub"), Some(&(20 + 65536 + 16448)));
        assert_eq!(read.get("small_sub"), Some(&16));
        assert!(!read.contains_key("no_frame"));
        assert_eq!(read.get("aligned_push"), Some(&24));
    }

    #[test]
    fn stack_frame_gate_reads_each_host_prologue_shape() {
        let read: HashMap<String, i64> = prologue_frames(HOST_FIXTURE)
            .into_iter()
            .map(|(f, n)| (n, f))
            .collect();
        assert_eq!(read.get("x86_pushes_and_sub"), Some(&(24 + 0x1598)));
        // Red if a probe's store counts against the instructions read: the last sub is past them.
        assert_eq!(
            read.get("x86_unrolled_probes"),
            Some(&(48 + 4 * 4096 + 0x2468))
        );
        // Red if the loop's own sub of a page is counted on top of its limit.
        assert_eq!(read.get("x86_probe_loop"), Some(&(0x9000 + 0x1E8)));
        assert_eq!(read.get("x86_add_of_minus_128"), Some(&136));
        // Red if a register sub is taken for a probe limit without a copy of sp before it.
        assert_eq!(read.get("x86_no_frame"), Some(&0));
        assert_eq!(read.get("a64_pair_and_sub"), Some(&(16 + 0x300)));
        // Red if the shift of a sub is lost, or a hex immediate read as decimal.
        assert_eq!(read.get("a64_shifted_sub"), Some(&(32 + 0x2000 + 0x470)));
        assert_eq!(read.get("a64_probe_loop"), Some(&(16 + 0x9000 + 0x1E0)));
        assert!(!frames(HOST_FIXTURE)
            .iter()
            .any(|(_, name)| name == "x86_no_frame"));
    }

    #[test]
    fn stack_frame_gate_judges_a_frame_against_half_the_stack() {
        let many: Vec<(i64, String)> = (0..MIN_FRAMED_FUNCTIONS)
            .map(|i| (100, format!("f{i}")))
            .collect();
        let with = |frame: i64| {
            let mut all = many.clone();
            all.push((frame, "task_entry".to_string()));
            all
        };
        assert!(judge("t", 16384, "f0", &with(4816)).0);
        let (ok, report) = judge("t", 16384, "task_entry", &with(28056));
        assert!(!ok);
        assert!(report.iter().any(|l| l.contains("28056")));
        assert!(judge("t", 16384, "task_entry", &with(8192)).0);
        assert!(!judge("t", 16384, "task_entry", &with(8193)).0);
        let (ok, report) = judge("t", 16384, "wz_task", &many);
        assert!(!ok);
        assert!(report.iter().any(|l| l.contains("no function named")));
        let (ok, report) = judge("t", 16384, "f0", &many[..3]);
        assert!(!ok);
        assert!(report.iter().any(|l| l.contains("not understood")));
        let (_, report) = judge("t", 16384, "task_entry", &with(4816));
        assert_eq!(
            report.last().unwrap(),
            "stack-frame: OK t: largest frame 4816 bytes (task_entry) against a 16384-byte \
             stack, budget 8192; task entry 4816 bytes; 51 function(s) with a frame"
        );
    }

    #[test]
    fn stack_frame_gate_follows_the_worst_chain_through_a_polled_task() {
        let chain = worst_chain(CHAIN_FIXTURE, "entry").expect("a chain");
        assert_eq!(chain.total, 112);
        let names: Vec<&str> = chain.path.iter().map(|(_, n)| n.as_str()).collect();
        assert_eq!(names, ["entry", "executor::poll_erased::<task>", "leaf"]);
        assert_eq!(chain.indirect, 1);
        assert!(judge_chain("t", 4096, Some(&chain), Some(112)).0);
        assert!(judge_chain("t", 4096, Some(&chain), Some(112 + PEAK_TOLERANCE)).0);
        let (ok, report) = judge_chain("t", 4096, Some(&chain), Some(112 + PEAK_TOLERANCE + 1));
        assert!(!ok);
        assert!(report.iter().any(|l| l.contains("commit")));
        assert!(!judge_chain("t", 111, Some(&chain), Some(112)).0);
        let (ok, report) = judge_chain("t", 4096, Some(&chain), None);
        assert!(ok);
        assert_eq!(report[2], "stack-chain:   +   24 entry");
        assert!(worst_chain(CHAIN_FIXTURE, "no_such_entry").is_none());
        assert!(!judge_chain("t", 4096, None, Some(112)).0);
    }

    #[test]
    fn stack_frame_gate_parses_as_its_argparse_does() {
        assert!(CLI.parse("p.py", &argv(&["--pop"])).is_ok());
        assert!(
            matches!(CLI.parse("p.py", &argv(&["-h", "--bogus"])), Err(stop) if stop.code == 0)
        );
        assert_eq!(
            error(&[]),
            "one of the arguments --check --population --selftest --list is required"
        );
        assert_eq!(
            error(&["--check", "frt", "--population"]),
            "argument --population: not allowed with argument --check"
        );
        assert_eq!(
            error(&["--check"]),
            "argument --check: expected one argument"
        );
        assert_eq!(error(&["--selftest", "x"]), "unrecognized arguments: x");
        assert_eq!(
            error(&["--selftest=1"]),
            "argument --selftest: ignored explicit argument '1'"
        );
        match CLI.parse("p.py", &argv(&["--check=frt", "--elf", "a.elf"])) {
            Ok(args) => {
                assert_eq!(args.value("check"), Some("frt"));
                assert_eq!(args.value("elf"), Some("a.elf"));
            }
            Err(_) => panic!("parses"),
        }
    }

    #[test]
    fn stack_frame_gate_check_answers_up_to_the_elf() {
        let unknown = check("nope", None);
        assert_eq!(unknown.code, 1);
        assert!(unknown
            .stderr
            .starts_with("stack-frame: unknown image `nope` (have ['frt', 'frt2', "));
        let needs = check("zephyr-fixed", None);
        assert_eq!(
            needs.stderr,
            "stack-frame: zephyr-fixed: its ELF is built where the caller says; pass --elf\n"
        );
        assert_eq!(check("frt", None).code, 1);
        assert_eq!(IMAGES.len(), 11);
    }
}

// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! `wz-round-prose --root <tree> <gate> --prose|--bullets <file>...`: [`wz_round_prose::ask`] of
//! the tree. What it prints and its exit code are those of the gate asked the same.

use std::cell::OnceCell;
use std::path::Path;
use std::process::ExitCode;

use wz_corpus::{Corpus, Tracer};
use wz_round_prose::{ask, Of};

const USAGE: &str =
    "usage: wz-round-prose --root <tree> upstream_citation_anchor_gate|tree_citation_gate --prose \
    <file>... | --root <tree> round_prose_shape --bullets <file>... | sources";

/// The digest of the sources this was built from, which `scripts/wz-verify.sh` gives its build and
/// asks of a binary before it keeps or runs it.
const SOURCES: Option<&str> = option_env!("WZ_VERIFY_SOURCES");

#[expect(
    clippy::disallowed_methods,
    reason = "the tree of the run, which the tracer it is given records"
)]
fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args == ["sources"] {
        println!("{}", SOURCES.unwrap_or("unknown"));
        return ExitCode::SUCCESS;
    }
    let answered = match args.as_slice() {
        [flag, root, question @ ..] if flag == "--root" => {
            let (root, tracer, read) = (Path::new(root), Tracer::default(), OnceCell::new());
            let corpus = || {
                read.get_or_init(|| {
                    Corpus::directory(root).map(|corpus| corpus.traced(tracer.clone()))
                })
                .as_ref()
                .map_err(Clone::clone)
            };
            let of = Of {
                root,
                tracer: &tracer,
                corpus: &corpus,
            };
            ask(&of, question).map(|report| report.emit())
        }
        _ => None,
    };
    answered.map_or_else(
        || {
            eprintln!("{USAGE}");
            ExitCode::from(2)
        },
        ExitCode::from,
    )
}

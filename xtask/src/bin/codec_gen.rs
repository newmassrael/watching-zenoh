// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! `codec-gen`: the codecs of the set its command line names ([`CodecSet::from_args`]),
//! generated with SCE's library. It holds no list of wz's, so a document added to the set does not
//! rebuild it; `scripts/build-codec-gen.sh` keeps it built for the SCE pin, and the xtask built
//! without its `forge` feature runs it.

use xtask::codec_set::CodecSet;

fn main() {
    let set = CodecSet::from_args(std::env::args_os().skip(1))
        .unwrap_or_else(|why| panic!("codec-gen: {why}"));
    xtask::forge::generate(&set);
}

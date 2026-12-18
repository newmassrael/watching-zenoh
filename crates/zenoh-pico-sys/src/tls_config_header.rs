// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

// The configuration header zenoh-pico's reading of a `tls/` endpoint's config is compiled with.
//
// pico's `tls/` link needs an Mbed TLS of 2.x or 3.x (`vendor/zenoh-pico/CMakeLists.txt` @
// `pkg_search_module(MBEDTLS REQUIRED`), which this build does not carry, so its library is built
// with the link off. The link's reading of its config (`vendor/zenoh-pico/src/link/config/tls.c` @
// `z_result_t _z_tls_config_from_strn(_z_str_intmap_t *strint, const char *s, size_t n) {`)
// needs no Mbed TLS: it is compiled apart, against the configuration the library was built with
// and the switch of the `tls/` link turned on, so the reading is pico's own code.

/// The line of the configuration header that turns pico's `tls/` link off.
const TLS_OFF: &str = "#define Z_FEATURE_LINK_TLS 0";

/// The line that turns it on.
const TLS_ON: &str = "#define Z_FEATURE_LINK_TLS 1";

/// `config_h`, the configuration header pico's build generated, with the `tls/` link turned on:
/// `None` unless the header turns it off on exactly one line, so a header that states the switch
/// another way is not compiled with a guess.
pub fn with_tls_link(config_h: &str) -> Option<String> {
    let mut off = config_h.lines().filter(|line| line.trim_end() == TLS_OFF);
    off.next()?;
    if off.next().is_some() {
        return None;
    }
    Some(
        config_h
            .lines()
            .map(|line| {
                if line.trim_end() == TLS_OFF {
                    TLS_ON
                } else {
                    line
                }
            })
            .collect::<Vec<_>>()
            .join("\n")
            + "\n",
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The switch is turned on where the header turns it off on one line, every other line kept;
    /// a header with no such line, with two, or with the link already on is not taken. Turned red
    /// by a header written with the link off, or one rewritten from a line it did not expect.
    #[test]
    fn the_tls_link_is_turned_on_where_one_line_turns_it_off() {
        let header = "#define Z_FEATURE_LINK_TCP 1\n#define Z_FEATURE_LINK_TLS 0\n#define X 2\n";
        assert_eq!(
            with_tls_link(header).as_deref(),
            Some("#define Z_FEATURE_LINK_TCP 1\n#define Z_FEATURE_LINK_TLS 1\n#define X 2\n")
        );
        assert_eq!(with_tls_link("#define Z_FEATURE_LINK_TLS 1\n"), None);
        assert_eq!(with_tls_link("#define X 0\n"), None);
        assert_eq!(
            with_tls_link("#define Z_FEATURE_LINK_TLS 0\n#define Z_FEATURE_LINK_TLS 0\n"),
            None
        );
    }
}

// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The grammar of a locator's text that needs no heap: the split of a locator's body into its
//! address, metadata and config spans, and the `serial/` and `unixpipe/` leaves, read into
//! borrowed parts and written into any [`TextOut`] sink.
//!
//! One grammar for every reader of a serial locator: the heap profile's `crate::locator`
//! builds its owned endpoint out of what [`read_serial_locator`] reads and writes it back with
//! [`write_serial_address_with_config`], and an engine with no heap reads and writes the same
//! text with the same two functions, so the two cannot come to disagree on a locator.

use crate::integer_text::read_u32;
use crate::joined_names;
use crate::text_out::TextOut;

/// zenoh's locator separators (`commons/zenoh-protocol/src/core/endpoint.rs`
/// @ `pub const PROTO_SEPARATOR: char = '/';` and the two after it), mirrored by pico
/// (`vendor/zenoh-pico/include/zenoh-pico/link/endpoint.h`
/// @ `#define LOCATOR_METADATA_SEPARATOR '?'` and `ENDPOINT_CONFIG_SEPARATOR`). Each is one ASCII
/// byte, as every separator of this grammar is: the text is cut where a byte search finds it, so a
/// cut is a char boundary and no character searcher is linked to find one.
pub(crate) const LOCATOR_METADATA_SEPARATOR: u8 = b'?';
pub(crate) const LOCATOR_CONFIG_SEPARATOR: u8 = b'#';
/// The separator of the pairs of a `key=value;...` span, and of a pair's key from its value.
pub(crate) const PAIR_SEPARATOR: u8 = b';';
pub(crate) const KEY_SEPARATOR: u8 = b'=';
/// The byte between the values of a key's list (zenoh `VALUE_SEPARATOR`).
pub(crate) const VALUE_SEPARATOR: u8 = b'|';

/// Where `part`, a view of `whole`, lies in it: the byte offsets a value read from `whole` keeps
/// in place of a copy of `part`, so the text it was read from stays its one copy. `None` for a
/// view of another text, or one past what a `u16` counts.
pub(crate) fn span_in(whole: &str, part: &str) -> Option<(u16, u16)> {
    let start = (part.as_ptr() as usize).checked_sub(whole.as_ptr() as usize)?;
    let end = start.checked_add(part.len())?;
    if end > whole.len() {
        return None;
    }
    Some((u16::try_from(start).ok()?, u16::try_from(end).ok()?))
}

/// The text `span` ([`span_in`]) names in `whole`: empty for a span that names none of it.
pub(crate) fn span_text(whole: &str, (start, end): (u16, u16)) -> &str {
    whole
        .get(usize::from(start)..usize::from(end))
        .unwrap_or_default()
}

/// `text` before and after its first `byte`, an ASCII byte, which neither half keeps; `None`
/// when it holds none. The one cut of every reader of a locator's text: the halves are taken
/// without asking again whether the cut lies between two characters, since an ASCII byte is a
/// whole character. Out of line, the search with it: every cut of a locator's or a config's text
/// calls it, read when a session opens and never on a frame, where in line the search and the
/// halves were a copy of their own in each reader.
#[inline(never)]
pub fn split_once_byte(text: &str, byte: u8) -> Option<(&str, &str)> {
    debug_assert!(byte.is_ascii());
    let at = text.bytes().position(|found| found == byte)?;
    // SAFETY: the byte at `at` is the ASCII `byte`, a whole character, so `at` lies on a character
    // boundary of `text`, and so does the end of that byte, the start of what follows it in
    // `rest`, at most at its end.
    unsafe {
        let rest = text.get_unchecked(at..);
        Some((text.get_unchecked(..at), rest.get_unchecked(1..)))
    }
}

/// The pieces of `text` between each `byte`, an ASCII byte, as `str::split` gives them: one empty
/// piece for an empty text.
pub fn split_byte(text: &str, byte: u8) -> BytePieces<'_> {
    BytePieces {
        rest: Some(text),
        byte,
    }
}

/// The iterator [`split_byte`] answers.
pub struct BytePieces<'a> {
    /// What is left to split; `None` once the last piece is given.
    rest: Option<&'a str>,
    byte: u8,
}

impl<'a> Iterator for BytePieces<'a> {
    type Item = &'a str;

    fn next(&mut self) -> Option<&'a str> {
        let rest = self.rest?;
        match split_once_byte(rest, self.byte) {
            Some((piece, after)) => {
                self.rest = Some(after);
                Some(piece)
            }
            None => {
                self.rest = None;
                Some(rest)
            }
        }
    }
}

/// The pairs of a `key=value;...` span, as [`split_byte`] gives its pieces: each `Ok((key, value))`,
/// cut at its first `=`, or `Err(pair)` for a pair with no `=`, which names no key. An empty pair is
/// none and is passed over here, as zenoh-pico's and upstream's readers pass over it, so no reader
/// tells it from a pair naming no key. The one walk of a span's pairs, for every reader of one (a
/// group's endpoint, a scout's, a link's config and its metadata, a serial link's options), each
/// reading the keys it knows by its own rules. A reader that passes over every pair naming no key
/// ([`config_value`]) needs none of that telling and keeps the two cuts.
pub fn pairs(span: &str) -> Pairs<'_> {
    Pairs(split_byte(span, PAIR_SEPARATOR))
}

/// The iterator [`pairs`] answers.
pub struct Pairs<'a>(BytePieces<'a>);

impl<'a> Iterator for Pairs<'a> {
    type Item = Result<(&'a str, &'a str), &'a str>;

    // Out of line: each reader of a span, a link's config and its metadata at least, carried a
    // copy of its own of the walk and of the cut.
    #[inline(never)]
    fn next(&mut self) -> Option<Self::Item> {
        let pair = self.0.find(|pair| !pair.is_empty())?;
        Some(split_once_byte(pair, KEY_SEPARATOR).ok_or(pair))
    }
}

/// The config span of an endpoint: everything after its first `#`, empty when it has none, as
/// zenoh's `config()` reads it (endpoint.rs:49-54). The span `split_locator_parts` answers as
/// `config` for the endpoint's body, read without splitting the rest.
pub fn endpoint_config(endpoint: &str) -> &str {
    split_once_byte(endpoint, LOCATOR_CONFIG_SEPARATOR).map_or("", |(_, config)| config)
}

/// The locator of an endpoint: its text before its first `?` or `#`, as zenoh-pico's link names
/// the locator it opens ([`crate::endpoint::EndpointView::locator`]), read without the parts after it.
pub fn endpoint_locator(endpoint: &str) -> &str {
    split_tail(endpoint).0
}

/// `text` before its first `?` or `#`, the metadata a `?` before every `#` opens up to the first
/// `#`, the config after the first `#`, and whether either separator was met: the one cut of an
/// endpoint's tail, for an endpoint's text ([`crate::endpoint::read_endpoint`]) and a locator's
/// body alike.
pub(crate) fn split_tail(text: &str) -> (&str, &str, &str, bool) {
    let Some(at) = text
        .bytes()
        .position(|byte| byte == LOCATOR_METADATA_SEPARATOR || byte == LOCATOR_CONFIG_SEPARATOR)
    else {
        return (text, "", "", false);
    };
    // SAFETY: the byte at `at` is an ASCII separator, a whole character, so `at` lies on a
    // character boundary of `text`, and so does the end of that byte, at most its end.
    let (head, separator, after) = unsafe {
        (
            text.get_unchecked(..at),
            *text.as_bytes().get_unchecked(at),
            text.get_unchecked(at.wrapping_add(1)..),
        )
    };
    if separator == LOCATOR_CONFIG_SEPARATOR {
        return (head, "", after, true);
    }
    let (metadata, config) =
        split_once_byte(after, LOCATOR_CONFIG_SEPARATOR).unwrap_or((after, ""));
    (head, metadata, config, true)
}

/// R311y469 — the three spans of a locator BODY (everything after the
/// `<proto>/` separator) under zenoh's canon form
/// `<proto>/<address>[?<metadata>][#<config>]`
/// (`commons/zenoh-protocol/src/core/endpoint.rs` @ `string is hence in the form of`).
///
/// Borrowed slices, so the split allocates nothing and every leaf can share it.
pub(crate) struct LocatorParts<'a> {
    /// Up to whichever of `?` / `#` comes first — zenoh `address()`
    /// (endpoint.rs:32-37), pico `_z_locator_address_from_string`
    /// (src/link/endpoint.c:110-137).
    pub(crate) address: &'a str,
    /// Between `?` and the following `#` — zenoh `metadata()` (endpoint.rs:39-47).
    /// Empty when there is no `?`.
    pub(crate) metadata: &'a str,
    /// Everything after the first `#` — zenoh `config()` (endpoint.rs:49-54).
    /// Empty when there is no `#`.
    pub(crate) config: &'a str,
}

/// R311y469 — split a locator body into address / metadata / config, mirroring
/// zenoh's three accessors. The single seam EVERY leaf goes through, so no leaf
/// can drift on where the address ends.
///
/// Before R311y469 the leaves split only `#` (and unixsock / unixpipe split
/// nothing at all), so a canon locator carrying `?<metadata>` pushed it into the
/// ADDRESS: R311y467 measured pico opening `<dev>` from
/// `serial/<dev>?meta=x#baudrate=115200` while wz built the device path
/// `<dev>?meta=x` and failed the open.
///
/// zenoh's own `metadata()` would panic on the non-canon order `#` before `?`
/// (a reversed slice); its `EndPoint::try_from` rejects that string outright
/// (endpoint.rs:626-630). Here the metadata span is simply empty in that case,
/// which agrees with zenoh byte-for-byte on every string zenoh accepts and
/// keeps `address` / `config` equal to its accessors on the rest.
pub(crate) fn split_locator_parts(body: &str) -> LocatorParts<'_> {
    let (address, metadata, config, _) = split_tail(body);
    LocatorParts {
        address,
        metadata,
        config,
    }
}

/// The scheme of a serial locator, `serial/<address>`.
pub const SERIAL_SCHEME: &str = "serial";
const SERIAL_BAUDRATE_KEY: &str = "baudrate";
// R2704 — the other three keys upstream's `pub mod config` declares, spelled
// exactly as upstream spells them so a zenoh-authored locator parses here.
const SERIAL_EXCLUSIVE_KEY: &str = "exclusive";
const SERIAL_TIMEOUT_KEY: &str = "tout";
const SERIAL_RELEASE_ON_CLOSE_KEY: &str = "release_on_close";

/// R2704 — upstream's default for `baudrate` when the locator omits it
/// (`io/zenoh-links/zenoh-link-serial/src/lib.rs` @ `const DEFAULT_BAUDRATE: u32 = 9_600;`).
///
/// wz used to REFUSE a serial locator with no `#baudrate=` tail, which matched
/// zenoh-pico (`vendor/zenoh-pico/src/link/transport/upper/serial_protocol.c`
/// @ `baudrate_str = _z_str_intmap_get(&endpoint->_config, SERIAL_CONFIG_BAUDRATE_KEY);`
/// feeds a parse that fails on the absent key) but not zenoh, which dials
/// `serial//dev/ttyUSB0` happily at 9600. A locator zenoh accepts and wz
/// refuses is a hole in the drop-in claim, and pico never EMITS such a locator,
/// so accepting it costs pico parity nothing.
pub const SERIAL_DEFAULT_BAUDRATE: u32 = 9_600;

/// R2704 — the three serial locator config keys beyond `baudrate`, with
/// upstream's own defaults.
///
/// zenoh's serial link declares FOUR keys in its `pub mod config`
/// (`io/zenoh-links/zenoh-link-serial/src/lib.rs`
/// @ `pub const PORT_EXCLUSIVE_RAW: &str = "exclusive";`) and reads every one off the endpoint
/// config; wz bound only `baudrate`, so a locator asking for any of the other three was silently
/// ignored. They are one struct rather than three loose fields because they share a fate: all three
/// are READ at the same place (the locator) and CONSUMED at the same place (the
/// tty open), and a default that lives in one named place cannot drift between
/// the parser and the renderer the way two hand-kept copies would.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SerialOptions {
    /// Claim the tty exclusively. Upstream default `true`
    /// (`@ const DEFAULT_EXCLUSIVE: bool = true;`).
    pub exclusive: bool,
    /// Port-level read timeout in MICROSECONDS — upstream's unit, not
    /// milliseconds (`@ const DEFAULT_TIMEOUT: u64 = 50_000;`, i.e. 50 ms).
    pub timeout_us: u64,
    /// Release the device when the link closes. Upstream default `true`
    /// (`@ const DEFAULT_RELEASE_ON_CLOSE: bool = true;`).
    pub release_on_close: bool,
}

impl SerialOptions {
    /// Upstream's default row: what a locator that names none of the three keys asks for.
    pub const UPSTREAM: Self = Self {
        exclusive: true,
        timeout_us: 50_000,
        release_on_close: true,
    };
}

impl Default for SerialOptions {
    fn default() -> Self {
        Self::UPSTREAM
    }
}

/// The address of a serial locator, borrowed from its text: a host device path
/// (`/dev/ttyUSB0`) or a TX/RX pin pair. Mirrors pico's
/// `_z_serial_endpoint_cfg_t` dev-vs-pins split
/// (`vendor/zenoh-pico/src/link/transport/upper/serial_protocol.c`
/// @ `static z_result_t _z_serial_endpoint_parse(`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SerialAddress<'a> {
    /// A device path opened by a host tty backend.
    Device(&'a str),
    /// A TX/RX GPIO pin pair (MCU UART HAL).
    Pins {
        /// The transmit pin.
        tx: u32,
        /// The receive pin.
        rx: u32,
    },
}

/// A `serial/...` locator read into its parts, borrowed from its text.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SerialLocatorText<'a> {
    /// The device or the pin pair.
    pub address: SerialAddress<'a>,
    /// The baud rate, [`SERIAL_DEFAULT_BAUDRATE`] when the locator names none. Carried as written:
    /// whether a backend can run a line at it is that backend's question when it opens the line
    /// (pico validates it at tty open, `vendor/zenoh-pico/src/link/transport/serial/tty_posix.c`
    /// @ `static speed_t _z_posix_tty_baudrate_to_speed(uint32_t baudrate) {`).
    pub baudrate: u32,
    /// The other three keys upstream reads.
    pub options: SerialOptions,
    /// The `?metadata` span, empty when there is none, for a reader that honours a key of it.
    pub metadata: &'a str,
    /// Whether the config holds a word with no `=` ([`LinkConfigRead::malformed`]), which
    /// zenoh-pico refuses; never under zenoh's rule.
    pub malformed: bool,
}

/// Why a text is not a serial locator.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SerialTextError<'a> {
    /// The text does not begin with the `serial/` scheme.
    NotSerialScheme,
    /// The address (between the scheme and the `?metadata` or `#config`) is empty.
    EmptyAddress,
    /// A value (the baud rate, or a pin) is not a positive `u32`: the text of it.
    BadNumber(&'a str),
}

/// Read a zenoh serial locator into its parts, allocating nothing.
///
/// Accepted forms (mirror of `_z_serial_endpoint_parse`,
/// `vendor/zenoh-pico/src/link/transport/upper/serial_protocol.c`
/// @ `static z_result_t _z_serial_endpoint_parse(`):
/// - device: `serial//dev/ttyUSB0#baudrate=115200`
/// - pins:   `serial/12.13#baudrate=115200`
///
/// The scheme is the substring before the first `/`; the remainder is
/// `<address>[?<metadata>][#<config>]`. An address containing `.` is read as a
/// `TX.RX` pin pair, otherwise as a device path — the same `.`-heuristic pico
/// uses (`vendor/zenoh-pico/src/link/transport/upper/serial_protocol.c`
/// @ `dot = strchr(address, '.');`).
///
/// The config is read by the one reader of a link's span ([`read_link_config`]) with `keys`, those
/// the link reads, by `rule`, the preset's: zenoh's link reads [`ZENOH_SERIAL_KEYS`] and takes a
/// key's first value; zenoh-pico's reads the rate alone and takes its last value (`vendor/zenoh-pico/include/zenoh-pico/link/config/serial.h` @
/// `#define SERIAL_CONFIG_BAUDRATE_STR "baudrate"`).
pub fn read_serial_locator(
    locator: &str,
    keys: LinkKeys,
    rule: PairRule,
) -> Result<SerialLocatorText<'_>, SerialTextError<'_>> {
    let (scheme, rest) = split_once_byte(locator, b'/').ok_or(SerialTextError::NotSerialScheme)?;
    if scheme != SERIAL_SCHEME {
        return Err(SerialTextError::NotSerialScheme);
    }
    let parts = split_locator_parts(rest);
    if parts.address.is_empty() {
        return Err(SerialTextError::EmptyAddress);
    }
    let read = read_link_config(parts.config, keys, rule);
    let baudrate = baudrate(&read.words)?;
    let options = options(&read.words);
    let address = match split_once_byte(parts.address, b'.') {
        Some((tx, rx)) => SerialAddress::Pins {
            tx: positive_u32(tx)?,
            rx: positive_u32(rx)?,
        },
        None => SerialAddress::Device(parts.address),
    };
    Ok(SerialLocatorText {
        address,
        baudrate,
        options,
        metadata: parts.metadata,
        malformed: read.malformed,
    })
}

/// Write the address of a serial locator and the `#config` it needs to be read back as it was
/// (everything after `serial/`), into `out`: what [`read_serial_locator`] reads.
///
/// The `#baudrate=` key is always written, even though the reader defaults it (R2704): zenoh-pico's
/// parser still requires the key, so a locator written without it is one a pico peer cannot read.
/// The other three are written only when they differ from upstream's default: written always,
/// they would change every serial locator this tree produces (and hand a pico peer three keys its
/// config map has no slot for); written never, a caller's choice would be lost at the first
/// reconnect, which reads this text again.
pub fn write_serial_address_with_config<W: TextOut + ?Sized>(
    out: &mut W,
    address: SerialAddress<'_>,
    baudrate: u32,
    options: SerialOptions,
) {
    match address {
        SerialAddress::Device(path) => out.push_str(path),
        SerialAddress::Pins { tx, rx } => {
            out.push_u64(u64::from(tx));
            out.push_str(".");
            out.push_u64(u64::from(rx));
        }
    }
    out.push_str("#");
    out.push_str(SERIAL_BAUDRATE_KEY);
    out.push_str("=");
    out.push_u64(u64::from(baudrate));
    let defaults = SerialOptions::UPSTREAM;
    if options.exclusive != defaults.exclusive {
        push_key(out, SERIAL_EXCLUSIVE_KEY);
        out.push_str(bool_text(options.exclusive));
    }
    if options.timeout_us != defaults.timeout_us {
        push_key(out, SERIAL_TIMEOUT_KEY);
        out.push_u64(options.timeout_us);
    }
    if options.release_on_close != defaults.release_on_close {
        push_key(out, SERIAL_RELEASE_ON_CLOSE_KEY);
        out.push_str(bool_text(options.release_on_close));
    }
}

/// `;key=`, the start of one more pair of the config list.
fn push_key<W: TextOut + ?Sized>(out: &mut W, key: &str) {
    out.push_str(";");
    out.push_str(key);
    out.push_str("=");
}

/// A flag as `{flag}` prints it, which is what upstream's `bool::from_str` reads back.
const fn bool_text(flag: bool) -> &'static str {
    if flag {
        "true"
    } else {
        "false"
    }
}

/// R2704 — read `exclusive`, `tout` and `release_on_close` out of the
/// `#`-delimited config tail, each falling back to upstream's default.
///
/// The fallback is upstream's and is deliberately looser than [`baudrate`]'s.
/// These three keys exist in zenoh only, and zenoh reads each as
/// `T::from_str(v).unwrap_or(DEFAULT)`
/// (`io/zenoh-links/zenoh-link-serial/src/lib.rs`
/// @ `pub fn get_exclusive(endpoint: &EndPoint) -> bool {`), so an unparseable value takes the
/// default and the locator still dials. `baudrate` is the one key BOTH references know, and
/// zenoh-pico REFUSES a malformed one, so the refusing arm stays there: where the two references
/// disagree about an error arm, wz takes the one that fails fast, and where only
/// zenoh has an opinion, wz takes zenoh's.
fn options(words: &LinkWords<'_>) -> SerialOptions {
    let defaults = SerialOptions::UPSTREAM;
    SerialOptions {
        exclusive: words
            .get(LinkKey::Exclusive)
            .and_then(|value| value.parse().ok())
            .unwrap_or(defaults.exclusive),
        timeout_us: words
            .get(LinkKey::Tout)
            .and_then(|value| value.parse().ok())
            .unwrap_or(defaults.timeout_us),
        release_on_close: words
            .get(LinkKey::ReleaseOnClose)
            .and_then(|value| value.parse().ok())
            .unwrap_or(defaults.release_on_close),
    }
}

/// `baudrate=<u32>` out of the `#`-delimited config tail (`key=value` pairs separated by `;`).
///
/// R2704 — ABSENT yields [`SERIAL_DEFAULT_BAUDRATE`], which is what zenoh does.
/// MALFORMED is [`SerialTextError::BadNumber`], because that is the arm both
/// references can be read for and zenoh-pico takes it: silently running a tty at
/// 9600 because someone typed `baudrate=115.200` is a misconfiguration this tree
/// refuses to paper over.
fn baudrate<'a>(words: &LinkWords<'a>) -> Result<u32, SerialTextError<'a>> {
    match words.get(LinkKey::Baudrate) {
        Some(value) => positive_u32(value),
        None => Ok(SERIAL_DEFAULT_BAUDRATE),
    }
}

/// A positive `u32` config value (baud rate or pin). Pico's `_z_serial_parse_u32`
/// (`vendor/zenoh-pico/src/link/transport/upper/serial_protocol.c`
/// @ `parsed == 0 || parsed > UINT32_MAX`) rejects zero — a `0` baud rate or pin
/// number is invalid — so `0` is a `BadNumber` here too, for parity.
fn positive_u32(text: &str) -> Result<u32, SerialTextError<'_>> {
    match read_u32(text) {
        Some(value) if value != 0 => Ok(value),
        _ => Err(SerialTextError::BadNumber(text)),
    }
}

/// The scheme of a unixpipe locator, `unixpipe/<path>`.
pub const UNIXPIPE_SCHEME: &str = "unixpipe";

/// zenoh's one unixpipe config key, the creation mode of the link's FIFOs
/// (`io/zenoh-links/zenoh-link-unixpipe/src/unix/mod.rs`
/// @ `pub const FILE_ACCESS_MASK: &str = "file_mask";`).
pub const UNIXPIPE_FILE_MASK_KEY: &str = "file_mask";

/// A `unixpipe/...` locator read into its parts, borrowed from its text.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct UnixpipeLocatorText<'a> {
    /// The base path of the link's FIFOs, to which a link appends `_uplink` and `_downlink`.
    pub path: &'a str,
    /// The `#file_mask=<n>` creation mode, `None` when the locator names none and the
    /// opener's default applies. Decimal, as upstream reads it
    /// (`io/zenoh-links/zenoh-link-unixpipe/src/unix/unicast.rs`
    /// @ `val.parse().unwrap_or(*FILE_ACCESS_MASK)`), so `file_mask=511` is `0o777`.
    pub file_mask: Option<u32>,
    /// The `?metadata` span, empty when there is none.
    pub metadata: &'a str,
}

/// Why a text is not a unixpipe locator.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UnixpipeTextError<'a> {
    /// The text does not begin with the `unixpipe/` scheme.
    NotUnixpipeScheme,
    /// The path (between the scheme and the `?metadata` or `#config`) is empty.
    EmptyPath,
    /// The `file_mask` value is not a decimal `u32`: the text of it. Upstream falls back to its
    /// default there; a typo in the one key that decides who else on the host may open the link is
    /// refused here instead.
    BadFileMask(&'a str),
}

/// Read a zenoh unixpipe locator into its parts, allocating nothing: `unixpipe/<path>`, the
/// path taken verbatim (an absolute one keeps its `/`: `unixpipe//tmp/wz.pipe` is the path
/// `/tmp/wz.pipe`), and the `file_mask` of the config span, never of the metadata one, the first
/// one written when there are several, as upstream's `Parameters::get` takes it. An empty value
/// is no mask.
pub fn read_unixpipe_locator(
    locator: &str,
) -> Result<UnixpipeLocatorText<'_>, UnixpipeTextError<'_>> {
    let (scheme, rest) =
        split_once_byte(locator, b'/').ok_or(UnixpipeTextError::NotUnixpipeScheme)?;
    if scheme != UNIXPIPE_SCHEME {
        return Err(UnixpipeTextError::NotUnixpipeScheme);
    }
    let parts = split_locator_parts(rest);
    if parts.address.is_empty() {
        return Err(UnixpipeTextError::EmptyPath);
    }
    Ok(UnixpipeLocatorText {
        path: parts.address,
        file_mask: unixpipe_file_mask(parts.config)?,
        metadata: parts.metadata,
    })
}

/// The `file_mask` a bare `key=value;...` config span names: the first one written, `None` when
/// it is absent or empty, [`UnixpipeTextError::BadFileMask`] when it is no decimal `u32`. The one
/// reader of the key, for a locator's config span and for the span upstream renders out of
/// `transport/link/unixpipe/file_access_mask` alike.
pub fn unixpipe_file_mask(config: &str) -> Result<Option<u32>, UnixpipeTextError<'_>> {
    match config_value(config, UNIXPIPE_FILE_MASK_KEY) {
        None | Some("") => Ok(None),
        Some(value) => read_u32(value)
            .map(Some)
            .ok_or(UnixpipeTextError::BadFileMask(value)),
    }
}

/// Write the path of a unixpipe locator and the `#file_mask=` it needs to be read back as it was
/// (everything after `unixpipe/`), into `out`: what [`read_unixpipe_locator`] reads. A locator
/// that names no mask is written without a config span.
pub fn write_unixpipe_path_with_config<W: TextOut + ?Sized>(
    out: &mut W,
    path: &str,
    file_mask: Option<u32>,
) {
    out.push_str(path);
    if let Some(mask) = file_mask {
        out.push_str("#");
        out.push_str(UNIXPIPE_FILE_MASK_KEY);
        out.push_str("=");
        out.push_u64(u64::from(mask));
    }
}

/// zenoh-pico's key of its `tcp/`, `udp/` and `ws/` links' config, the wake period of a blocking
/// receive (`vendor/zenoh-pico/include/zenoh-pico/link/config/tcp.h` @
/// `#define TCP_CONFIG_TOUT_STR "tout"`), which no peer observes
/// (`endpoint::Scheme::pico_config_keys` says why) and a program that reads its session itself
/// waits by. zenoh's links read no such key and pass it over, as every key they do not read
/// (`io/zenoh-links/zenoh-link-tcp/src/utils.rs` @
/// `pub(crate) async fn new(config: &'a Config<'a>) -> ZResult<Self> {`), so both presets open an
/// endpoint that states it, and an engine takes it whatever its value: the zenoh-pico library
/// judges the value and hands the engine the wait.
pub const TOUT_KEY: &str = "tout";

/// zenoh's two buffer keys of a stream socket, which its tcp and tls links read from an endpoint's
/// config and from their kind's configuration rendered under it
/// (`io/zenoh-link-commons/src/lib.rs` @ `pub const TCP_SO_SND_BUF: &str = "so_sndbuf";` and the
/// line after it).
pub const SO_SNDBUF_KEY: &str = "so_sndbuf";
/// The receive half of [`SO_SNDBUF_KEY`].
pub const SO_RCVBUF_KEY: &str = "so_rcvbuf";

/// The two buffers a config span states for a stream socket, each `None` where it states none.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct StreamBuffers {
    /// `so_sndbuf`: the `SO_SNDBUF` the socket is given before it connects or binds.
    pub send: Option<u32>,
    /// `so_rcvbuf`: the `SO_RCVBUF` likewise. Set before a connect, it bounds the window the
    /// connection offers.
    pub receive: Option<u32>,
}

impl StreamBuffers {
    /// What a span that states neither key answers.
    pub const NONE: StreamBuffers = StreamBuffers {
        send: None,
        receive: None,
    };

    /// These buffers laid over `under`, key by key: an endpoint's own over its link kind's, as
    /// upstream's manager lays an endpoint's parameters over the kind's
    /// (`io/zenoh-transport/src/unicast/manager.rs` @ `// Overwrite config with current endpoint parameters`).
    pub fn over(self, under: StreamBuffers) -> StreamBuffers {
        StreamBuffers {
            send: self.send.or(under.send),
            receive: self.receive.or(under.receive),
        }
    }
}

/// A value of an endpoint's config its reader refuses: its key and its text.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct BadStreamBuffer<'a> {
    /// The key of the row ([`NumberKey`], [`WordKey`]) whose reader refused the value.
    pub key: &'static str,
    /// The value as written.
    pub value: &'a str,
}

/// The two buffers a bare `key=value;...` config span states, each the first value written, as
/// upstream's `Parameters::get` takes it, read as a `u32` as upstream's links parse it
/// (`io/zenoh-links/zenoh-link-tcp/src/utils.rs` @ `if let Some(size) = config.get(TCP_SO_RCV_BUF) {`):
/// an empty value, one that is no decimal and one past a `u32` are refused with their key, the
/// receive buffer's first, in upstream's order. The one reader of the two keys, for an endpoint's
/// config span and for the span a link kind's configuration is rendered into, on every engine.
pub fn stream_buffers(config: &str) -> Result<StreamBuffers, BadStreamBuffer<'_>> {
    let receive = SO_RCVBUF.read(config)?;
    let send = SO_SNDBUF.read(config)?;
    Ok(StreamBuffers { send, receive })
}

/// A numeric key of an endpoint's config: a row of the one table of them, read by the one reader
/// of them ([`NumberKey::read`]), so a new key is a row here and not a reader of its own.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct NumberKey {
    /// The key as written in the span.
    pub key: &'static str,
    /// The least value taken.
    pub least: u32,
    /// The most value taken.
    pub most: u32,
}

impl NumberKey {
    /// The first value `config` gives this key ([`config_value`]), `None` where it gives none,
    /// read as [`Self::value`] reads it.
    pub fn read(self, config: &str) -> Result<Option<u32>, BadStreamBuffer<'_>> {
        config_value(config, self.key)
            .map(|value| self.value(value))
            .transpose()
    }

    /// `value`, written for this key: a value that is no `u32` decimal, or one outside
    /// `least..=most`, is refused with the key and the value.
    #[inline]
    pub fn value(self, value: &str) -> Result<u32, BadStreamBuffer<'_>> {
        number_of(self.key, self.least, self.most, value)
    }
}

/// [`NumberKey::value`] of the row's fields. Out of line: one body for every row, given each field
/// apart, since a row handed whole is passed by the address of a constant that holds one.
#[inline(never)]
fn number_of<'a>(
    key: &'static str,
    least: u32,
    most: u32,
    value: &'a str,
) -> Result<u32, BadStreamBuffer<'a>> {
    match read_u32(value) {
        Some(number) if least <= number && number <= most => Ok(number),
        _ => Err(BadStreamBuffer { key, value }),
    }
}

/// [`SO_SNDBUF_KEY`]: any `u32`, as upstream's links parse it
/// (`io/zenoh-links/zenoh-link-tcp/src/utils.rs` @ `if let Some(size) = config.get(TCP_SO_RCV_BUF) {`).
pub const SO_SNDBUF: NumberKey = NumberKey {
    key: SO_SNDBUF_KEY,
    least: 0,
    most: u32::MAX,
};
/// [`SO_RCVBUF_KEY`], as [`SO_SNDBUF`].
pub const SO_RCVBUF: NumberKey = NumberKey {
    key: SO_RCVBUF_KEY,
    ..SO_SNDBUF
};

/// The key of an endpoint's config that states the batch its links offer in place of the session's
/// (`link-settings`): a key of wz's own, which no link of either preset reads. The batch both ends
/// use stays the smaller of the two offers.
pub const BATCH_SIZE_KEY: &str = "batch_size";

/// [`BATCH_SIZE_KEY`]: a batch a link's InitSyn or InitAck can carry, 0 naming none.
pub const BATCH_SIZE: NumberKey = NumberKey {
    key: BATCH_SIZE_KEY,
    least: 1,
    most: u16::MAX as u32,
};

/// A key of an endpoint's config whose value is one of a few words: a row of the one table of
/// them, read by the one reader of them ([`WordKey::read`]), as a number is a [`NumberKey`]'s.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct WordKey {
    /// The key as written in the span.
    pub key: &'static str,
    /// The words the key takes, each read as its place among them: one text, a space between two.
    pub words: &'static str,
}

impl WordKey {
    /// The place among [`Self::words`] of the first value `config` gives this key
    /// ([`config_value`]), `None` where it gives none, read as [`Self::word`] reads it.
    pub fn read(self, config: &str) -> Result<Option<usize>, BadStreamBuffer<'_>> {
        config_value(config, self.key)
            .map(|value| self.word(value))
            .transpose()
    }

    /// The place among [`Self::words`] of `value`, written for this key: a value that is none of
    /// the words is refused with the key and the value.
    #[inline]
    pub fn word(self, value: &str) -> Result<usize, BadStreamBuffer<'_>> {
        word_of(self.key, self.words, value)
    }
}

/// [`WordKey::word`] of the row's fields. Out of line and given each field apart, as
/// [`number_of`] is.
#[inline(never)]
fn word_of<'a>(
    key: &'static str,
    words: &'static str,
    value: &'a str,
) -> Result<usize, BadStreamBuffer<'a>> {
    split_byte(words, b' ')
        .position(|word| word == value)
        .ok_or(BadStreamBuffer { key, value })
}

/// The key of an endpoint's config that has its links write each message as a frame of its own,
/// at once, in place of the windows the session batches in (`link-settings`): a key of wz's own.
pub const BATCHING_KEY: &str = "batching";

/// [`BATCHING_KEY`]: `off` alone, the key absent being the session's batching.
pub const BATCHING: WordKey = WordKey {
    key: BATCHING_KEY,
    words: "off",
};

/// The key of an endpoint's config that states where a write filter sends a write on its links, in
/// place of the session's `write-filter-scope` (`link-settings`): a key of wz's own.
pub const WRITE_FILTER_SCOPE_KEY: &str = "write_filter_scope";

/// [`WRITE_FILTER_SCOPE_KEY`]: the policy's values, in the order of its enum
/// (`crate::policy::WriteFilterScope`).
pub const WRITE_FILTER_SCOPE: WordKey = WordKey {
    key: WRITE_FILTER_SCOPE_KEY,
    words: "session link off",
};

/// A key a link reads of its endpoint's `#config` span: a row of the one table of them, read by
/// the one reader of a link's span ([`read_link_config`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LinkKey {
    /// [`TOUT_KEY`], taken whatever its value, which the zenoh-pico library reads and no engine.
    Tout,
    /// `iface` (`crate::group_locator::IFACE_KEY`): the interface a `udp/` dial's socket is
    /// placed on, and with `link-socket-place` every link's of [`SOCKET_PLACE_KEYS`], whose value
    /// the dial or the listener reads where it places the socket.
    Iface,
    /// [`SO_SNDBUF`].
    SoSndbuf,
    /// [`SO_RCVBUF`].
    SoRcvbuf,
    /// [`BATCH_SIZE`].
    BatchSize,
    /// [`BATCHING`].
    Batching,
    /// `join`: the groups a `udp/` group's endpoint joins, one value its reader splits.
    Join,
    /// `ttl` (`crate::group_locator::TTL_KEY`).
    Ttl,
    /// `bind` (`crate::group_locator::BIND_KEY`).
    Bind,
    /// `dscp` (`crate::group_locator::DSCP_KEY`).
    Dscp,
    /// `retry_period_init_ms`: the first wait between the dials of the endpoint, upstream's
    /// (`commons/zenoh-config/src/connection_retry.rs` @
    /// `if let Some(val) = config.get("retry_period_init_ms") {`).
    RetryPeriodInitMs,
    /// `retry_period_max_ms`: the longest of those waits, upstream's.
    RetryPeriodMaxMs,
    /// `retry_period_increase_factor`: what each wait is the last one times, upstream's.
    RetryPeriodIncreaseFactor,
    /// [`RECONNECT_ATTEMPT_TIMEOUT_KEY`].
    ReconnectAttemptTimeoutMs,
    /// [`WAIT_BEFORE_CLOSE_KEY`].
    WaitBeforeCloseMs,
    /// [`TX_NO_PROGRESS_WINDOW_KEY`].
    TxNoProgressWindowUs,
    /// `root_ca_certificate`, the first of a `tls/` link's material ([`TLS_MATERIAL`]): read
    /// with the session's into the session's, by no row here.
    RootCaCertificate,
    /// `root_ca_certificate_base64`.
    RootCaCertificateBase64,
    /// `listen_private_key`.
    ListenPrivateKey,
    /// `listen_private_key_base64`.
    ListenPrivateKeyBase64,
    /// `listen_certificate`.
    ListenCertificate,
    /// `listen_certificate_base64`.
    ListenCertificateBase64,
    /// `enable_mtls`.
    EnableMtls,
    /// `connect_private_key`.
    ConnectPrivateKey,
    /// `connect_private_key_base64`.
    ConnectPrivateKeyBase64,
    /// `connect_certificate`.
    ConnectCertificate,
    /// `connect_certificate_base64`.
    ConnectCertificateBase64,
    /// `verify_name_on_connect`.
    VerifyNameOnConnect,
    /// `psk`, the first of a link's pre-shared key ([`TLS_PSK`]): read from the locator alone
    /// by the open of a `tls/` or a `dtls/` link, by no row here.
    Psk,
    /// `psk_identity`.
    PskIdentity,
    /// [`TRANSPORT_KEY`]: the transport a `tls/` link of a pre-shared key runs on, read from the
    /// locator alone beside its key, by no row here.
    Transport,
    /// [`MIN_TLS_VERSION_KEY`]: the least version of TLS a `tls/` link of a pre-shared key takes,
    /// read from the locator alone beside its key, by no row here.
    MinTlsVersion,
    /// `SERIAL_BAUDRATE_KEY`: a `serial/` line's rate, the key both presets' serial links read.
    Baudrate,
    /// `SERIAL_EXCLUSIVE_KEY`: zenoh's serial link alone reads it; its timeout is [`Self::Tout`].
    Exclusive,
    /// `SERIAL_RELEASE_ON_CLOSE_KEY`: zenoh's serial link alone reads it.
    ReleaseOnClose,
    /// `ethtype`: a `reth/` link's frame type (`crate::raweth_link::parse_reth_locator`).
    Ethtype,
    /// `mapping`: a `reth/` link's table of keys to MACs.
    Mapping,
    /// `whitelist`: the MACs a `reth/` link takes frames from.
    Whitelist,
    /// `initial_mtu`, the first of [`QUIC_TUNING_KEYS`]: read by the `quic/` link's host, by no row
    /// here.
    InitialMtu,
    /// `mtu_discovery_interval_secs`.
    MtuDiscoveryIntervalSecs,
    /// `segmentation_offload`.
    SegmentationOffload,
}

impl LinkKey {
    /// The bytes the longest key any link is known to read is written in, whether the build reads it
    /// or not: a length alone, so no byte of the image names a key the build leaves out.
    pub const LONGEST: usize = {
        let (mut rows, mut longest): (&[(Self, bool)], usize) = (&Self::DECLARED, 0);
        while let [(key, _), rest @ ..] = rows {
            if longest < key.name().len() {
                longest = key.name().len();
            }
            rows = rest;
        }
        longest
    };

    /// Every row, in the order a key is looked up, with whether the build reads it: the keys of
    /// zenoh-pico's `tcp/` and `udp/` links in every build (`tout`, `iface`, `join`:
    /// `vendor/zenoh-pico/include/zenoh-pico/link/config/tcp.h` @ `#define TCP_CONFIG_TOUT_KEY`,
    /// `vendor/zenoh-pico/include/zenoh-pico/link/config/udp.h` @ `#define UDP_CONFIG_JOIN_KEY`),
    /// and every other key where a capability of the build that reads it is built. A row the
    /// build does not read is not in its table ([`Self::TABLE`]), so no byte of the image names
    /// it, and a span's pair of it is a key no link of the build reads.
    const DECLARED: [(Self, bool); 41] = [
        (Self::Tout, true),
        (Self::Iface, true),
        (Self::SoSndbuf, cfg!(feature = "stream-socket-buffers")),
        (Self::SoRcvbuf, cfg!(feature = "stream-socket-buffers")),
        (Self::BatchSize, cfg!(feature = "link-settings")),
        (Self::Batching, cfg!(feature = "link-settings")),
        (Self::Join, true),
        (Self::Ttl, GROUP_KEYS),
        (Self::Bind, GROUP_KEYS || PLACE_KEYS),
        (Self::Dscp, GROUP_KEYS || PLACE_KEYS),
        (Self::RetryPeriodInitMs, cfg!(feature = "link-times")),
        (Self::RetryPeriodMaxMs, cfg!(feature = "link-times")),
        (
            Self::RetryPeriodIncreaseFactor,
            cfg!(feature = "link-times"),
        ),
        (
            Self::ReconnectAttemptTimeoutMs,
            cfg!(feature = "link-times"),
        ),
        (Self::WaitBeforeCloseMs, cfg!(feature = "link-times")),
        (Self::TxNoProgressWindowUs, cfg!(feature = "link-times")),
        (Self::RootCaCertificate, TLS_KEYS),
        (Self::RootCaCertificateBase64, TLS_KEYS),
        (Self::ListenPrivateKey, TLS_KEYS),
        (Self::ListenPrivateKeyBase64, TLS_KEYS),
        (Self::ListenCertificate, TLS_KEYS),
        (Self::ListenCertificateBase64, TLS_KEYS),
        (Self::EnableMtls, TLS_KEYS),
        (Self::ConnectPrivateKey, TLS_KEYS),
        (Self::ConnectPrivateKeyBase64, TLS_KEYS),
        (Self::ConnectCertificate, TLS_KEYS),
        (Self::ConnectCertificateBase64, TLS_KEYS),
        (Self::VerifyNameOnConnect, TLS_KEYS),
        (Self::Psk, TLS_PSK_ROWS),
        (Self::PskIdentity, TLS_PSK_ROWS),
        (Self::Transport, TLS_PSK_ROWS),
        (Self::MinTlsVersion, TLS_PSK_ROWS),
        (Self::Baudrate, SERIAL_KEYS),
        (Self::Exclusive, SERIAL_KEYS),
        (Self::ReleaseOnClose, SERIAL_KEYS),
        (Self::Ethtype, RAWETH_KEYS),
        (Self::Mapping, RAWETH_KEYS),
        (Self::Whitelist, RAWETH_KEYS),
        (Self::InitialMtu, QUIC_KEYS),
        (Self::MtuDiscoveryIntervalSecs, QUIC_KEYS),
        (Self::SegmentationOffload, QUIC_KEYS),
    ];

    /// How many rows the build reads.
    const BUILT: usize = {
        let (mut rows, mut count): (&[(Self, bool)], usize) = (&Self::DECLARED, 0);
        while let [(_, built), rest @ ..] = rows {
            if *built {
                count = count.wrapping_add(1);
            }
            rows = rest;
        }
        count
    };

    /// The keys the build reads ([`Self::DECLARED`]), in their order: the one table a span is
    /// walked against, laid out when the build is compiled. Their names are one text
    /// ([`KEY_NAMES`]) and their values are read by a match ([`Self::read_into`]), so the table
    /// holds no address a shared library's loader relocates.
    const TABLE: [Self; Self::BUILT] = {
        let mut table = [Self::Tout; Self::BUILT];
        let mut rows: &[(Self, bool)] = &Self::DECLARED;
        let mut places: &mut [Self] = &mut table;
        while let [(key, built), rest @ ..] = rows {
            if *built {
                places = match places {
                    [place, after @ ..] => {
                        *place = *key;
                        after
                    }
                    none => none,
                };
            }
            rows = rest;
        }
        table
    };

    /// The name of each key of the build's table, in its order.
    const TABLE_NAMES: [&'static str; Self::BUILT] = {
        let mut names = [""; Self::BUILT];
        let mut keys: &[Self] = &Self::TABLE;
        let mut places: &mut [&str] = &mut names;
        while let [key, rest @ ..] = keys {
            places = match places {
                [place, after @ ..] => {
                    *place = key.name();
                    after
                }
                none => none,
            };
            keys = rest;
        }
        names
    };

    /// The place of `key` in the build's table, `None` for a key the build does not read.
    const fn slot(key: Self) -> Option<usize> {
        let (mut rows, mut at): (&[Self], usize) = (&Self::TABLE, 0);
        while let [row, rest @ ..] = rows {
            if *row as u8 == key as u8 {
                return Some(at);
            }
            rows = rest;
            at = at.wrapping_add(1);
        }
        None
    }

    /// Whether a link of the build reads the key (`Self::DECLARED`).
    pub const fn read_by_the_build(self) -> bool {
        Self::slot(self).is_some()
    }

    /// The key as a span names it, read off the build's table: the name a reading writes back. A
    /// key the build does not read has none here, and no reading takes a value of it.
    pub fn written(self) -> &'static str {
        Self::slot(self).map_or("", key_name_at)
    }

    /// `value` read into the key's member of `row`; `None` for a key a reader reads by its own
    /// rules from the words a walk took ([`LinkWords`]).
    fn read_into<'a>(
        self,
        row: &mut LinkConfigRow,
        value: &'a str,
    ) -> Option<Result<(), BadStreamBuffer<'a>>> {
        // A key the build does not read is answered by no reader, so a build that reads none of the
        // four compiles none of them.
        match self {
            Self::SoSndbuf if const { Self::SoSndbuf.read_by_the_build() } => {
                Some(read_so_sndbuf(row, value))
            }
            Self::SoRcvbuf if const { Self::SoRcvbuf.read_by_the_build() } => {
                Some(read_so_rcvbuf(row, value))
            }
            Self::BatchSize if const { Self::BatchSize.read_by_the_build() } => {
                Some(read_batch_size(row, value))
            }
            Self::Batching if const { Self::Batching.read_by_the_build() } => {
                Some(read_batching(row, value))
            }
            Self::SoSndbuf
            | Self::SoRcvbuf
            | Self::BatchSize
            | Self::Batching
            | Self::Tout
            | Self::Iface
            | Self::Join
            | Self::Ttl
            | Self::Bind
            | Self::Dscp
            | Self::RetryPeriodInitMs
            | Self::RetryPeriodMaxMs
            | Self::RetryPeriodIncreaseFactor
            | Self::ReconnectAttemptTimeoutMs
            | Self::WaitBeforeCloseMs
            | Self::TxNoProgressWindowUs
            | Self::RootCaCertificate
            | Self::RootCaCertificateBase64
            | Self::ListenPrivateKey
            | Self::ListenPrivateKeyBase64
            | Self::ListenCertificate
            | Self::ListenCertificateBase64
            | Self::EnableMtls
            | Self::ConnectPrivateKey
            | Self::ConnectPrivateKeyBase64
            | Self::ConnectCertificate
            | Self::ConnectCertificateBase64
            | Self::VerifyNameOnConnect
            | Self::Psk
            | Self::PskIdentity
            | Self::Transport
            | Self::MinTlsVersion
            | Self::Baudrate
            | Self::Exclusive
            | Self::ReleaseOnClose
            | Self::Ethtype
            | Self::Mapping
            | Self::Whitelist
            | Self::InitialMtu
            | Self::MtuDiscoveryIntervalSecs
            | Self::SegmentationOffload => None,
        }
    }

    /// Whether a log line, an error or a `Debug` form shows the value an endpoint gives the key
    /// (`crate::endpoint::ShownEndpoint`). No secret is shown: a private key's text and a
    /// pre-shared key. The keys that name a private key's file hold a path, which is not one. A
    /// new key is judged here or the build fails.
    const fn shows_its_value(self) -> bool {
        match self {
            Self::ListenPrivateKeyBase64 | Self::ConnectPrivateKeyBase64 | Self::Psk => false,
            Self::Tout
            | Self::Iface
            | Self::SoSndbuf
            | Self::SoRcvbuf
            | Self::BatchSize
            | Self::Batching
            | Self::Join
            | Self::Ttl
            | Self::Bind
            | Self::Dscp
            | Self::RetryPeriodInitMs
            | Self::RetryPeriodMaxMs
            | Self::RetryPeriodIncreaseFactor
            | Self::ReconnectAttemptTimeoutMs
            | Self::WaitBeforeCloseMs
            | Self::TxNoProgressWindowUs
            | Self::RootCaCertificate
            | Self::RootCaCertificateBase64
            | Self::ListenPrivateKey
            | Self::ListenCertificate
            | Self::ListenCertificateBase64
            | Self::EnableMtls
            | Self::ConnectPrivateKey
            | Self::ConnectCertificate
            | Self::ConnectCertificateBase64
            | Self::VerifyNameOnConnect
            | Self::PskIdentity
            | Self::Transport
            | Self::MinTlsVersion
            | Self::Baudrate
            | Self::Exclusive
            | Self::ReleaseOnClose
            | Self::Ethtype
            | Self::Mapping
            | Self::Whitelist
            | Self::InitialMtu
            | Self::MtuDiscoveryIntervalSecs
            | Self::SegmentationOffload => true,
        }
    }

    /// The key as written in a span.
    pub const fn name(self) -> &'static str {
        match self {
            Self::Tout => TOUT_KEY,
            Self::Iface => crate::group_locator::IFACE_KEY,
            Self::SoSndbuf => SO_SNDBUF_KEY,
            Self::SoRcvbuf => SO_RCVBUF_KEY,
            Self::BatchSize => BATCH_SIZE_KEY,
            Self::Batching => BATCHING_KEY,
            Self::Join => "join",
            Self::Ttl => crate::group_locator::TTL_KEY,
            Self::Bind => crate::group_locator::BIND_KEY,
            Self::Dscp => crate::group_locator::DSCP_KEY,
            Self::RetryPeriodInitMs => "retry_period_init_ms",
            Self::RetryPeriodMaxMs => "retry_period_max_ms",
            Self::RetryPeriodIncreaseFactor => "retry_period_increase_factor",
            Self::ReconnectAttemptTimeoutMs => RECONNECT_ATTEMPT_TIMEOUT_KEY,
            Self::WaitBeforeCloseMs => WAIT_BEFORE_CLOSE_KEY,
            Self::TxNoProgressWindowUs => TX_NO_PROGRESS_WINDOW_KEY,
            Self::RootCaCertificate => "root_ca_certificate",
            Self::RootCaCertificateBase64 => "root_ca_certificate_base64",
            Self::ListenPrivateKey => "listen_private_key",
            Self::ListenPrivateKeyBase64 => "listen_private_key_base64",
            Self::ListenCertificate => "listen_certificate",
            Self::ListenCertificateBase64 => "listen_certificate_base64",
            Self::EnableMtls => "enable_mtls",
            Self::ConnectPrivateKey => "connect_private_key",
            Self::ConnectPrivateKeyBase64 => "connect_private_key_base64",
            Self::ConnectCertificate => "connect_certificate",
            Self::ConnectCertificateBase64 => "connect_certificate_base64",
            Self::VerifyNameOnConnect => "verify_name_on_connect",
            Self::Psk => "psk",
            Self::PskIdentity => "psk_identity",
            Self::Transport => TRANSPORT_KEY,
            Self::MinTlsVersion => MIN_TLS_VERSION_KEY,
            Self::Baudrate => SERIAL_BAUDRATE_KEY,
            Self::Exclusive => SERIAL_EXCLUSIVE_KEY,
            Self::ReleaseOnClose => SERIAL_RELEASE_ON_CLOSE_KEY,
            Self::Ethtype => "ethtype",
            Self::Mapping => "mapping",
            Self::Whitelist => "whitelist",
            Self::InitialMtu => "initial_mtu",
            Self::MtuDiscoveryIntervalSecs => "mtu_discovery_interval_secs",
            Self::SegmentationOffload => "segmentation_offload",
        }
    }
}

/// The keys of [`LinkKey`] a link reads, as one set.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct LinkKeys(u64);

impl LinkKeys {
    /// No key: a link that reads no `#config` span.
    pub const NONE: Self = Self(0);

    /// This set and `key`.
    pub const fn with(self, key: LinkKey) -> Self {
        Self(self.0 | 1 << key as u64)
    }

    /// The set of `keys`.
    pub const fn of(keys: &[LinkKey]) -> Self {
        let mut set = Self::NONE;
        let mut rest = keys;
        while let [key, tail @ ..] = rest {
            set = set.with(*key);
            rest = tail;
        }
        set
    }

    /// This set and every key of `other`.
    pub const fn and(self, other: Self) -> Self {
        Self(self.0 | other.0)
    }

    /// This set less every key of `other`.
    pub const fn without(self, other: Self) -> Self {
        Self(self.0 & !other.0)
    }

    /// Whether `key` is of this set.
    pub const fn has(self, key: LinkKey) -> bool {
        self.0 & (1 << key as u64) != 0
    }

    /// The set as its bits, the form a type keeps it in ([`PickedWords`]).
    pub const fn bits(self) -> u64 {
        self.0
    }

    /// How many keys the set holds.
    pub const fn count(self) -> usize {
        self.0.count_ones() as usize
    }

    /// How many keys of the set come before `key`: its row among them ([`PickedWords`]).
    pub const fn rank(self, key: LinkKey) -> usize {
        (self.0 & (1u64 << key as u64).wrapping_sub(1)).count_ones() as usize
    }

    /// Every key the build reads (`LinkKey::TABLE`).
    pub const BUILT: Self = {
        let mut keys = Self::NONE;
        let mut rows: &[LinkKey] = &LinkKey::TABLE;
        while let [key, rest @ ..] = rows {
            keys = keys.with(*key);
            rows = rest;
        }
        keys
    };
}

/// The keys of an endpoint's config that say where the socket of its link is bound and how its
/// packets are marked (`link-socket-place`): the NIC, a dial's own address and the traffic class,
/// which upstream's tcp, tls, udp and quic links read (`io/zenoh-link-commons/src/lib.rs` @
/// `pub const BIND_SOCKET: &str = "bind";`).
pub const SOCKET_PLACE_KEYS: LinkKeys = LinkKeys::NONE
    .with(LinkKey::Iface)
    .with(LinkKey::Bind)
    .with(LinkKey::Dscp);

/// The keys of a `quic/` endpoint's config that size and send the datagrams of its connections
/// (`quic-tuning-keys`), which the link's host reads and judges off the text it dials or listens on,
/// as upstream's links read them (`io/zenoh-link-commons/src/quic/utils.rs` @
/// `pub const QUIC_INITIAL_MTU: &str = "initial_mtu";`).
pub const QUIC_TUNING_KEYS: LinkKeys = LinkKeys::NONE
    .with(LinkKey::InitialMtu)
    .with(LinkKey::MtuDiscoveryIntervalSecs)
    .with(LinkKey::SegmentationOffload);

/// The keys a link's statement reads of its endpoint (`link-settings`): its batch and whether it
/// batches at all.
pub const BATCH_KEYS: LinkKeys = LinkKeys::NONE
    .with(LinkKey::BatchSize)
    .with(LinkKey::Batching);

/// The keys of the waits between the dials of an endpoint that upstream reads off any endpoint's
/// config, over its session's `connect/retry`
/// (`commons/zenoh-config/src/connection_retry.rs` @ `pub fn get_retry_config(`): read by the
/// endpoint's link where the build states its times apart from the session's (`link-times`).
pub const RETRY_KEYS: LinkKeys = LinkKeys::NONE
    .with(LinkKey::RetryPeriodInitMs)
    .with(LinkKey::RetryPeriodMaxMs)
    .with(LinkKey::RetryPeriodIncreaseFactor);

/// The key of an endpoint's config that bounds each dial of it after its link was lost, in
/// milliseconds, in place of the session's `RECONNECT_ATTEMPT_TIMEOUT_MS`: a key of wz's own, as
/// no upstream bounds a dial per endpoint. A network may answer one link's dial slower than
/// another's, which the protocol leaves to each link.
pub const RECONNECT_ATTEMPT_TIMEOUT_KEY: &str = "reconnect_attempt_timeout_ms";

/// The key of an endpoint's config that bounds, in milliseconds, how long a message that may not
/// be dropped waits for room on the endpoint's link, in place of the session's
/// `wait_before_close`: a key of wz's own, as upstream's wait is its transport's
/// (`io/zenoh-transport/src/manager.rs` @ `pub wait_before_close: Duration,`).
pub const WAIT_BEFORE_CLOSE_KEY: &str = "wait_before_close_ms";

/// The key of an endpoint's config that bounds, in microseconds, how long such a message waits on
/// the endpoint's link with nothing of it going out, in place of the session's
/// `TX_NO_PROGRESS_WINDOW_US`: a key of wz's own, as the window is.
pub const TX_NO_PROGRESS_WINDOW_KEY: &str = "tx_no_progress_window_us";

/// The keys of wz's own of the times of an endpoint's link (`link-times`): each dial's bound
/// after a loss, a message's total wait for room and its wait with no progress. A key absent
/// leaves the session's.
pub const LINK_TIME_KEYS: LinkKeys = LinkKeys::NONE
    .with(LinkKey::ReconnectAttemptTimeoutMs)
    .with(LinkKey::WaitBeforeCloseMs)
    .with(LinkKey::TxNoProgressWindowUs);

/// The twelve keys of a `tls/` link's material, in the order zenoh-pico's `tls/` link maps them
/// (`vendor/zenoh-pico/include/zenoh-pico/link/config/tls.h` @ `#define TLS_CONFIG_MAPPING_BUILD`):
/// keys whose values the session's material is merged with, read by no row here.
pub const TLS_MATERIAL: [LinkKey; 12] = [
    LinkKey::RootCaCertificate,
    LinkKey::RootCaCertificateBase64,
    LinkKey::ListenPrivateKey,
    LinkKey::ListenPrivateKeyBase64,
    LinkKey::ListenCertificate,
    LinkKey::ListenCertificateBase64,
    LinkKey::EnableMtls,
    LinkKey::ConnectPrivateKey,
    LinkKey::ConnectPrivateKeyBase64,
    LinkKey::ConnectCertificate,
    LinkKey::ConnectCertificateBase64,
    LinkKey::VerifyNameOnConnect,
];

/// [`TLS_MATERIAL`] as one set.
pub const TLS_MATERIAL_KEYS: LinkKeys = LinkKeys::of(&TLS_MATERIAL);

/// The two keys of a link of a pre-shared key (RFC 4279), the key as hex and the identity it is
/// named by: read from the endpoint's locator alone, beside the link's own keys and its material.
pub const TLS_PSK: [LinkKey; 2] = [LinkKey::Psk, LinkKey::PskIdentity];

/// The key of a `tls/` endpoint of a pre-shared key that names the transport its link runs on:
/// `tls`, a stream, as with no such key, or `dtls`, the `dtls/` link of the same address and key.
/// Read from the endpoint alone, as its key is, so two endpoints of one session may name two.
pub const TRANSPORT_KEY: &str = "transport";

/// The key of a `tls/` endpoint of a pre-shared key that states the least version of TLS its link
/// takes: `1.3`, as with no such key, or `1.2`, which meets a peer that speaks no TLS 1.3 on TLS
/// 1.2 where the build has that version's exchange of a key. Read from the endpoint alone, as its
/// key is, so two endpoints of one session may state two.
pub const MIN_TLS_VERSION_KEY: &str = "min_tls_version";

/// [`TLS_PSK`], [`TRANSPORT_KEY`] and [`MIN_TLS_VERSION_KEY`] as one set: the keys of a link of a
/// pre-shared key.
pub const TLS_PSK_KEYS: LinkKeys = LinkKeys::of(&TLS_PSK)
    .with(LinkKey::Transport)
    .with(LinkKey::MinTlsVersion);

/// The keys zenoh's serial link reads (`io/zenoh-links/zenoh-link-serial/src/lib.rs` @
/// `pub const PORT_EXCLUSIVE_RAW: &str = "exclusive";`): the rate, whether the line is the
/// link's alone, its timeout and whether it is let go of at the close.
pub const ZENOH_SERIAL_KEYS: LinkKeys = LinkKeys::NONE
    .with(LinkKey::Baudrate)
    .with(LinkKey::Exclusive)
    .with(LinkKey::Tout)
    .with(LinkKey::ReleaseOnClose);

/// The values a link reads of its endpoint's config, each `None` or `false` where the span
/// states none.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct LinkConfigRow {
    /// [`SO_SNDBUF`] and [`SO_RCVBUF`].
    pub buffers: StreamBuffers,
    /// [`BATCH_SIZE`].
    pub batch: Option<u16>,
    /// [`BATCHING`]'s `off`.
    pub unbatched: bool,
}

/// The names of the keys the build reads in one text, each followed by a NUL, in the order of its
/// table ([`LinkKey::TABLE`]).
const KEY_NAME_BYTES: [u8; joined_names::text_len(&LinkKey::TABLE_NAMES)] =
    joined_names::text_of(&LinkKey::TABLE_NAMES);
const KEY_NAMES: &str = joined_names::as_text(&KEY_NAME_BYTES);

/// Where each name ends in [`KEY_NAMES`].
const KEY_NAME_ENDS: [u16; LinkKey::BUILT] = joined_names::ends_of(&LinkKey::TABLE_NAMES);

/// The name of the key at `at` of the build's table.
fn key_name_at(at: usize) -> &'static str {
    joined_names::name_at(KEY_NAMES, &KEY_NAME_ENDS, at)
}

/// Whether the value an endpoint gives `name` is shown where its text is
/// (`crate::endpoint::ShownEndpoint`), as the name holds no secret; `None` for a name the build
/// does not know, whose value is never shown, since it may be a secret's own mistyped. The names
/// beside those of [`LinkKey`] are the two of zenoh's metadata and, in a build that reads an
/// endpoint by zenoh's rule, the ones its links and its runtime read by readers of their own;
/// compared in place, for a table of them would hold addresses a shared library's loader
/// relocates.
pub(crate) fn shows_the_value_of(name: &str) -> Option<bool> {
    let key = LinkKey::TABLE
        .iter()
        .enumerate()
        .find(|(at, _)| key_name_at(*at) == name);
    if let Some((_, key)) = key {
        return Some(key.shows_its_value());
    }
    let beside = matches!(name, "rel" | "prio")
        || (const { !PairRule::OF_THE_BUILD.is_pico() }
            && matches!(
                name,
                "exit_on_failure"
                    | "root_ca_certificate_file"
                    | "root_ca_certificate_raw"
                    | "listen_private_key_file"
                    | "listen_certificate_file"
                    | "listen_certificate_raw"
                    | "connect_private_key_file"
                    | "connect_certificate_file"
                    | "connect_certificate_raw"
                    | "tls_handshake_timeout_ms"
                    | "close_link_on_expiration"
                    | "file_mask"
            ));
    beside.then_some(true)
}

/// Whether a group's `ttl`, `bind` and `dscp` are read: by the build's group sockets
/// (`multicast-locator-keys`), or, where the build reads by zenoh's rule
/// ([`PairRule::OF_THE_BUILD`], which every reader of a group passes), to be refused by name.
const GROUP_KEYS: bool =
    cfg!(feature = "multicast-locator-keys") || !PairRule::OF_THE_BUILD.is_pico();

/// Whether the links of the build place their sockets as their endpoints state
/// ([`SOCKET_PLACE_KEYS`]).
const PLACE_KEYS: bool = cfg!(feature = "link-socket-place");

/// Whether the build has a link made of a `tls/` endpoint's material.
const TLS_KEYS: bool = cfg!(feature = "carries-tls-material-at-link");

/// Whether the build has a link made of a pre-shared key its endpoint states. A build without one
/// reads `psk` as a key no link knows, which refuses the open of a `tls/` endpoint.
const TLS_PSK_ROWS: bool = cfg!(feature = "carries-tls-psk-at-link");

/// Whether the build has a `serial/` link. A build without one reads no key of a `serial/`
/// text: it opens no link of it, and what it reads of one is its address.
const SERIAL_KEYS: bool = cfg!(feature = "transport-link-serial");

/// Whether the build has a `reth/` link.
const RAWETH_KEYS: bool = cfg!(feature = "transport-link-raweth");

/// Whether the build has a `quic/` link that reads [`QUIC_TUNING_KEYS`].
const QUIC_KEYS: bool = cfg!(feature = "quic-tuning-keys");

fn read_so_sndbuf<'a>(row: &mut LinkConfigRow, value: &'a str) -> Result<(), BadStreamBuffer<'a>> {
    row.buffers.send = Some(SO_SNDBUF.value(value)?);
    Ok(())
}

fn read_so_rcvbuf<'a>(row: &mut LinkConfigRow, value: &'a str) -> Result<(), BadStreamBuffer<'a>> {
    row.buffers.receive = Some(SO_RCVBUF.value(value)?);
    Ok(())
}

fn read_batch_size<'a>(row: &mut LinkConfigRow, value: &'a str) -> Result<(), BadStreamBuffer<'a>> {
    row.batch = u16::try_from(BATCH_SIZE.value(value)?).ok();
    Ok(())
}

fn read_batching<'a>(row: &mut LinkConfigRow, value: &'a str) -> Result<(), BadStreamBuffer<'a>> {
    BATCHING.word(value)?;
    row.unbatched = true;
    Ok(())
}

/// Which value of a key written twice in a span a reader takes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RepeatedKey {
    /// The first; later ones are passed over unread.
    First,
    /// The last; earlier ones are not judged.
    Last,
}

/// What a word of a span with no `=` is to a reader.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BareWord {
    /// A key with an empty value.
    Key,
    /// No pair: the span is malformed, as is one that ends in an empty pair no text follows.
    Malformed,
}

/// How a span's pairs are walked: a preset's rule, which the reader of a span is handed. Under
/// either a pair of a key not read is told as left and the walk goes on past it: a reading that
/// ended there would drop, untold, a check a later key asks of the link's peer.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PairRule {
    /// Which value of a key written twice is taken.
    pub repeated: RepeatedKey,
    /// What a word with no `=` is.
    pub bare: BareWord,
}

impl PairRule {
    /// Upstream's: `Parameters::get` takes a key's first value, and a word with no `=` is a key
    /// of an empty one (`commons/zenoh-protocol/src/core/parameters.rs` @
    /// `fn split_once(s: &str, c: char) -> (&str, &str) {`).
    pub const ZENOH: Self = Self {
        repeated: RepeatedKey::First,
        bare: BareWord::Key,
    };

    /// zenoh-pico's (`src/protocol/config.c` @ `z_result_t _z_str_intmap_from_strn(`): the map's
    /// `insert` replaces a key's value, and a rest of the span with no `=` is refused. Its loop
    /// also `break`s at a key not in the link's table, which leaves every key after it unread and
    /// says nothing: a defect of its, not read here.
    pub const PICO: Self = Self {
        repeated: RepeatedKey::Last,
        bare: BareWord::Malformed,
    };

    /// Whether this is zenoh-pico's rule, whose build reads the keys of pico's own links.
    pub const fn is_pico(self) -> bool {
        matches!(self.bare, BareWord::Malformed)
    }

    /// The rule of the build's value of `endpoint-pair-rule`, which every reader of an endpoint
    /// reads by: no session hands a reader another, so a build's images hold one rule's readers.
    pub const OF_THE_BUILD: Self =
        <crate::policy::EndpointPairRule as crate::policy_binding::PolicyValue>::DEFAULT.rule();
}

impl crate::policy::EndpointPairRule {
    /// The rule this value of `endpoint-pair-rule` names.
    pub const fn rule(self) -> PairRule {
        match crate::policy_binding::in_build(self) {
            Self::Pico => PairRule::PICO,
            Self::Zenoh => PairRule::ZENOH,
        }
    }
}

/// The raw value a walk took of each key of the set `KEYS` (the bits of a [`LinkKeys`]), as
/// written, each at its row among the keys of the set ([`LinkKeys::rank`]); `N` is the count of
/// the set. A reader that reads a key by rules of its own (a group's `join` list, its `bind`
/// address) reads it from here. A reading of every key keeps the set of every key the build
/// reads ([`LinkWords`]); a reader of a few keys keeps those alone ([`Self::read_in`]), so its
/// frame holds room for those alone. The set is a constant of the type, so a key's row is one too
/// where the key is: a read of a word is a load. Either is written, and its rows read, by one body
/// (`read_span`), given the set and the words as a run of any length.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PickedWords<'a, const KEYS: u64, const N: usize> {
    words: [Option<&'a str>; N],
}

/// The words of every key the build reads: what a reading of every key keeps
/// ([`LinkConfigRead::words`]).
pub type LinkWords<'a> = PickedWords<'a, { LinkKeys::BUILT.bits() }, { LinkKey::BUILT }>;

impl<const KEYS: u64, const N: usize> Default for PickedWords<'_, KEYS, N> {
    fn default() -> Self {
        Self::new()
    }
}

impl<'a, const KEYS: u64, const N: usize> PickedWords<'a, KEYS, N> {
    /// The set of the keys kept.
    const KEPT: LinkKeys = LinkKeys(KEYS);

    /// No word yet of any key of the set.
    #[inline]
    pub const fn new() -> Self {
        const {
            assert!(Self::KEPT.count() == N, "a row for each key kept");
            assert!(
                KEYS & !LinkKeys::BUILT.bits() == 0,
                "a walk counts the rows of the keys the build reads alone"
            );
        };
        Self { words: [None; N] }
    }

    /// The value taken of `key`, `None` where the span states none, `key` was not read or not
    /// kept, or the build reads no such key.
    #[inline]
    pub fn get(&self, key: LinkKey) -> Option<&'a str> {
        if !Self::KEPT.has(key) {
            return None;
        }
        self.words.get(Self::KEPT.rank(key)).copied().flatten()
    }

    /// Take the word of each key of the set from `config`, as [`read_link_config`] takes it, into
    /// these words, which hold none yet and stay where their reader keeps them. Hands back the
    /// values of the keys that have a row ([`LinkConfigRead::row`]), and the first value, in the
    /// table's order, that its row refuses ([`LinkConfigRead::bad`]), which states nothing in the
    /// row.
    pub fn read_in(
        &mut self,
        config: &'a str,
        rule: PairRule,
    ) -> (LinkConfigRow, Option<BadStreamBuffer<'a>>) {
        let read = read_span(config, Self::KEPT, rule, self.at());
        (read.row, read.bad)
    }

    /// Where a walk writes the words it takes of the kept keys.
    #[inline]
    fn at(&mut self) -> WordsAt<'_, 'a> {
        WordsAt {
            keys: Self::KEPT,
            words: &mut self.words,
        }
    }
}

/// The keys that have a row (`LinkKey::read_into`), in the table's order ([`LinkKey::DECLARED`]),
/// which is the order the first refusal among them is told in.
const ROW_KEYS: [LinkKey; 4] = [
    LinkKey::SoSndbuf,
    LinkKey::SoRcvbuf,
    LinkKey::BatchSize,
    LinkKey::Batching,
];

/// Whether the build reads any key that has a row: one that reads none holds no reading of rows.
const READS_ROWS: bool = LinkKeys::of(&ROW_KEYS).bits() & LinkKeys::BUILT.bits() != 0;

/// What a reading of a span tells of it beside the words it took.
struct SpanRead<'a> {
    extent: ConfigExtent,
    row: LinkConfigRow,
    bad: Option<BadStreamBuffer<'a>>,
}

/// The reading of `config` by `rule`, for every set of words kept: the walk takes the value of
/// each key of `keys` into `words`, and the words of the keys that have a row are read into it.
fn read_span<'a>(
    config: &'a str,
    keys: LinkKeys,
    rule: PairRule,
    words: WordsAt<'_, 'a>,
) -> SpanRead<'a> {
    // Most endpoints state no config, and each is read by the open and by each link made of it:
    // the words hold none and stay so, and no key's row is looked for among them.
    if config.is_empty() {
        return SpanRead {
            extent: ConfigExtent::default(),
            row: LinkConfigRow::default(),
            bad: None,
        };
    }
    let WordsAt { keys: kept, words } = words;
    let extent = walk_pairs(
        config,
        keys,
        rule,
        Some(WordsAt {
            keys: kept,
            words: &mut *words,
        }),
    );
    let mut row = LinkConfigRow::default();
    let mut bad = None;
    if READS_ROWS {
        for key in ROW_KEYS {
            let word = if kept.has(key) {
                words.get(kept.rank(key)).copied().flatten()
            } else {
                None
            };
            if let Some(Err(refused)) = word.and_then(|value| key.read_into(&mut row, value)) {
                bad.get_or_insert(refused);
            }
        }
    }
    SpanRead { extent, row, bad }
}

/// Where a walk writes the words it takes ([`walk_pairs`]): each kept key's at its row among
/// the kept keys, of any count.
struct WordsAt<'w, 'a> {
    keys: LinkKeys,
    words: &'w mut [Option<&'a str>],
}

/// What [`read_link_config`] read of a span.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct LinkConfigRead<'a> {
    /// The values of the keys read that have a row.
    pub row: LinkConfigRow,
    /// The value taken of each key read.
    pub words: LinkWords<'a>,
    /// Whether a pair names no key of the set read: a pair a link of that set leaves unread,
    /// which the open refuses or tells (`crate::endpoint::EndpointView::admits_keys`).
    pub left: bool,
    /// Whether a word of the span has no `=`, under [`BareWord::Malformed`]: the span is refused.
    pub malformed: bool,
    /// The first value taken of a key of the set, in the table's order, that its row refuses.
    pub bad: Option<BadStreamBuffer<'a>>,
}

/// The one reading of a link's `#config` span, for the driver's reading of an endpoint's text,
/// the open's judgement of it, the statement a link reads of it and a group's endpoint alike: each
/// pair walked once by `rule`, the value it takes of each key of `keys` kept as written and then
/// read into the key's member, so a value `rule` does not take is not judged. A pair of a key
/// outside `keys` is told as left, and a value a key's row refuses as bad, so a caller reads the
/// whole span by one walk whatever it asks of it. Out of line, as the reading it hands back is
/// made in [`read_link_config_in`]: inlined, each caller would hold the place and its copy, and
/// the reading's start, in its own frame and its own code. A caller that keeps the reading where
/// it reads it calls [`read_link_config_in`] itself.
#[inline(never)]
pub fn read_link_config(config: &str, keys: LinkKeys, rule: PairRule) -> LinkConfigRead<'_> {
    let mut place = core::mem::MaybeUninit::uninit();
    *read_link_config_in(config, keys, rule, &mut place)
}

/// [`read_link_config`] of `config` written into `place`, where its caller keeps it: every field
/// of it the reading's. Out of line, one body for every caller, so no frame of the reading holds
/// one of its own to hand back.
#[inline(never)]
pub fn read_link_config_in<'a, 'p>(
    config: &'a str,
    keys: LinkKeys,
    rule: PairRule,
    place: &'p mut core::mem::MaybeUninit<LinkConfigRead<'a>>,
) -> &'p mut LinkConfigRead<'a> {
    // A reading of every key: the walk keeps the words of every key the build reads.
    let read = place.write(LinkConfigRead::default());
    let span = read_span(config, keys, rule, read.words.at());
    read.left = span.extent.left;
    read.malformed = span.extent.malformed;
    read.row = span.row;
    read.bad = span.bad;
    read
}

/// What a walk of a span read of it apart from the values it took: whether it left a pair unread
/// and whether the rule refuses the span, as [`read_link_config`] tells them.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct ConfigExtent {
    /// [`LinkConfigRead::left`].
    pub left: bool,
    /// [`LinkConfigRead::malformed`].
    pub malformed: bool,
}

/// [`read_link_config`]'s walk of `config` with no value kept: for a reader that asks only
/// whether the reading refuses the span or leaves a pair of it (a pair judged alone), which then
/// holds no room for the values of every key and their rows.
#[inline]
pub fn config_extent(config: &str, keys: LinkKeys, rule: PairRule) -> ConfigExtent {
    walk_pairs(config, keys, rule, None)
}

impl LinkKeys {
    /// The bytes the longest key of the set the build reads is written in.
    pub fn longest(self) -> usize {
        let of_the_set = |(at, key): (usize, &LinkKey)| {
            let name = if self.has(*key) { key_name_at(at) } else { "" };
            name.len()
        };
        let keys = LinkKey::TABLE.iter().enumerate();
        keys.map(of_the_set).max().unwrap_or(0)
    }

    /// Whether `pair` of a config names a key of the set the build reads, or by the build's rule
    /// no pair at all, which refuses the config's form.
    pub fn reads(self, pair: &str) -> bool {
        !config_extent(pair, self, PairRule::OF_THE_BUILD).left
    }
}

/// The one walk of a span's pairs by `rule`, the value taken of each key of `keys` written into
/// `words` where there are any. Out of line: one body for the readers of the values and the
/// reader of the extent alike.
#[inline(never)]
fn walk_pairs<'a>(
    config: &'a str,
    keys: LinkKeys,
    rule: PairRule,
    mut words: Option<WordsAt<'_, 'a>>,
) -> ConfigExtent {
    let mut extent = ConfigExtent::default();
    let kept = words.as_ref().map_or(LinkKeys::NONE, |words| words.keys);
    let mut rest = config;
    while !rest.is_empty() {
        let pair;
        (pair, rest) = split_once_byte(rest, PAIR_SEPARATOR).unwrap_or((rest, ""));
        let (key, value) = match split_once_byte(pair, KEY_SEPARATOR) {
            Some(cut) => cut,
            None if rule.bare == BareWord::Malformed && (!pair.is_empty() || rest.is_empty()) => {
                extent.malformed = true;
                break;
            }
            None if pair.is_empty() => continue,
            None => (pair, ""),
        };
        // Each name is cut out of the one text where the one before it ended, the table walked in
        // its order. The kept keys passed on the way are the row of the one found among them
        // (`LinkKeys::rank`), counted here as a core without a bit count has a body for one.
        let mut from: usize = 0;
        let mut passed: usize = 0;
        let Some((found, _)) = LinkKey::TABLE
            .iter()
            .zip(&KEY_NAME_ENDS)
            .find(|(row, end)| {
                let end = usize::from(**end);
                let name = KEY_NAME_BYTES.get(from..end);
                from = end.wrapping_add(1);
                let found = keys.has(**row) && name == Some(key.as_bytes());
                passed = passed.wrapping_add(usize::from(!found && kept.has(**row)));
                found
            })
        else {
            extent.left = true;
            continue;
        };
        let slot = words
            .as_mut()
            .filter(|_| kept.has(*found))
            .and_then(|words| words.words.get_mut(passed));
        if let Some(word) = slot.filter(|word| word.is_none() || rule.repeated == RepeatedKey::Last)
        {
            *word = Some(value);
        }
    }
    extent
}

/// The first value a `key=value;...` span gives `key`, as upstream's `Parameters::get` reads it;
/// `None` when no pair names it. The one reader of a key of a span, for this grammar's leaves and
/// for a reader of an endpoint's config elsewhere ([`endpoint_config`]). Out of line: a reader
/// of several keys (a group's endpoint reads five) carried the walk of the pairs once per key.
#[inline(never)]
pub fn config_value<'a>(config: &'a str, key: &'a str) -> Option<&'a str> {
    split_byte(config, PAIR_SEPARATOR)
        .filter_map(|pair| split_once_byte(pair, KEY_SEPARATOR))
        .find(|(k, _)| *k == key)
        .map(|(_, value)| value)
}

/// The last value a `key=value;...` span gives `key`, as zenoh-pico's reading keeps it
/// (`vendor/zenoh-pico/src/protocol/config.c` @ `_z_str_intmap_insert(strint, key, p_value);`);
/// `None` when no pair names it.
pub fn last_config_value<'a>(config: &'a str, key: &'a str) -> Option<&'a str> {
    let mut last = config_value(config, key)?;
    while let Some(later) = span_in(config, last)
        .and_then(|(_, end)| config_value(config.get(usize::from(end)..)?, key))
    {
        last = later;
    }
    Some(last)
}

/// Every key a `key=value;...` span names, in the order written: a pair with no `=` names none.
/// The one reader of a span's keys, for a reader that checks them against a set with a heap or
/// without one (an engine's endpoint metadata).
pub fn config_keys(config: &str) -> impl Iterator<Item = &str> {
    split_byte(config, PAIR_SEPARATOR)
        .filter_map(|pair| split_once_byte(pair, KEY_SEPARATOR))
        .map(|(key, _)| key)
}

/// A `dscp` value in upstream's exact accepted set, or `None`.
///
/// Mirrors `parse_dscp`
/// (`io/zenoh-link-commons/src/dscp.rs` @ `dscp.split('|')`): `|`-separated
/// integers OR-ed together, each decimal, `0x`/`0X` hexadecimal, or `0B`
/// binary. Upstream also lists a `0xb` binary prefix, but its `0x` arm is tried
/// first and takes every string that prefix could match, so `0xb101` is
/// hexadecimal there and here. Mirrored rather than corrected: an operator's
/// string must mean the same thing to both implementations. Any part that does
/// not parse refuses the whole value, as upstream's `reduce` over `Option`s does.
pub fn parse_dscp_value(value: &str) -> Option<u32> {
    fn part(s: &str) -> Option<u32> {
        if let Some(hex) = ["0x", "0X"].iter().find_map(|p| s.strip_prefix(p)) {
            u32::from_str_radix(hex, 16).ok()
        } else if let Some(bin) = ["0xb", "0B"].iter().find_map(|p| s.strip_prefix(p)) {
            u32::from_str_radix(bin, 2).ok()
        } else {
            read_u32(s)
        }
    }
    split_byte(value, VALUE_SEPARATOR)
        .map(part)
        .reduce(|a, b| Some(a? | b?))
        .flatten()
}

#[cfg(test)]
mod tests {
    use super::{
        read_serial_locator, read_unixpipe_locator, write_serial_address_with_config,
        write_unixpipe_path_with_config, SerialLocatorText, SerialOptions, SerialTextError,
        UnixpipeLocatorText, UnixpipeTextError,
    };
    use crate::text_out::FixedText;

    /// The keys of a socket's place are read where the build's links place their sockets
    /// (`link-socket-place`), or where it has a group's link, whose keys two of them are; any other
    /// build reads them as keys no link knows, passed over. Turned red by a row
    /// left out of a build that places sockets, or read by one that has no use for it.
    #[test]
    fn a_sockets_place_is_read_where_the_build_places_sockets() {
        use super::{read_link_config, LinkKey, PairRule, GROUP_KEYS, SOCKET_PLACE_KEYS};
        let built = cfg!(feature = "link-socket-place") || GROUP_KEYS;
        for (key, text) in [
            (LinkKey::Bind, "bind=10.0.0.9:0;tout=5"),
            (LinkKey::Dscp, "dscp=0x28;tout=5"),
        ] {
            let keys = SOCKET_PLACE_KEYS.with(LinkKey::Tout);
            let read = read_link_config(text, keys, PairRule::PICO);
            assert_eq!(read.words.get(key).is_some(), built, "{text}");
            assert_eq!(read.words.get(LinkKey::Tout), Some("5"));
            assert_eq!(read.left, !built, "{text}");
        }
    }

    /// The keys a `quic/` link's datagrams are sized and sent by are read where the build has that
    /// link (`quic-tuning-keys`); any other build passes over them as keys no link knows. Turned
    /// red by a row left out of a build with the link, or read by one without.
    #[test]
    fn a_quic_links_tuning_is_read_where_the_build_has_the_link() {
        use super::{read_link_config, LinkKey, PairRule, QUIC_TUNING_KEYS};
        let built = cfg!(feature = "quic-tuning-keys");
        let read = read_link_config(
            "initial_mtu=1400;mtu_discovery_interval_secs=5;segmentation_offload=false;tout=5",
            QUIC_TUNING_KEYS.with(LinkKey::Tout),
            PairRule::PICO,
        );
        for (key, value) in [
            (LinkKey::InitialMtu, "1400"),
            (LinkKey::MtuDiscoveryIntervalSecs, "5"),
            (LinkKey::SegmentationOffload, "false"),
        ] {
            assert_eq!(read.words.get(key), built.then_some(value), "{key:?}");
        }
        assert_eq!(read.words.get(LinkKey::Tout), Some("5"));
    }

    /// A link of a pre-shared key reads `psk`, `psk_identity`, `transport` and
    /// `min_tls_version` beside its material where the build has one (`carries-tls-psk-at-link`); a build without one passes over them as
    /// keys no link knows, and tells it left them. Turned red by a pre-shared key's row left out of a build that has the link, or read
    /// by one that has none.
    #[test]
    fn a_pre_shared_key_is_read_where_the_build_has_its_link() {
        use super::{read_link_config, LinkKey, PairRule, TLS_PSK_KEYS};
        let read = read_link_config(
            "psk=0a0b;psk_identity=n;transport=dtls;min_tls_version=1.2;tout=5",
            TLS_PSK_KEYS.with(LinkKey::Tout),
            PairRule::PICO,
        );
        let built = cfg!(feature = "carries-tls-psk-at-link");
        assert_eq!(read.words.get(LinkKey::Psk), built.then_some("0a0b"));
        assert_eq!(read.words.get(LinkKey::PskIdentity), built.then_some("n"));
        assert_eq!(read.words.get(LinkKey::Transport), built.then_some("dtls"));
        assert_eq!(
            read.words.get(LinkKey::MinTlsVersion),
            built.then_some("1.2")
        );
        assert_eq!(read.words.get(LinkKey::Tout), Some("5"));
        assert_eq!(read.left, !built);
        assert_eq!(LinkKey::Psk.name(), "psk");
        assert_eq!(LinkKey::PskIdentity.name(), "psk_identity");
        assert_eq!(LinkKey::Transport.name(), "transport");
        assert_eq!(LinkKey::MinTlsVersion.name(), "min_tls_version");
    }

    /// The pairs of a span are the pieces a split at `;` gives but the empty ones, each cut at its
    /// first `=`, a pair with no `=` handed as it is. Turned red by a walk that hands an empty
    /// pair, ends at one, cuts at a later `=`, or drops the last pair.
    #[test]
    fn the_pairs_of_a_span_are_its_pieces_cut_at_their_first_equals() {
        let walked: std::vec::Vec<_> = super::pairs(";a=1;;b;c=x=y;d=").collect();
        assert_eq!(
            walked,
            [Ok(("a", "1")), Err("b"), Ok(("c", "x=y")), Ok(("d", ""))]
        );
        assert_eq!(super::pairs("").count(), 0);
        assert_eq!(super::pairs(";;").count(), 0);
        assert_eq!(
            super::pairs("k=v").collect::<std::vec::Vec<_>>(),
            [Ok(("k", "v"))]
        );
    }

    /// An endpoint's batch is the first value its config states for the key; no key, another key
    /// that holds its name, and a pair with no `=` state none; 0, a value that is no `u16` and one
    /// past it are refused with the key and the value. Turned red by a
    /// 0 let through (`self.least <= number`), a value past the row's most let through
    /// (`number <= self.most`), a value read off another key, or a refusal that names another key.
    #[test]
    fn an_endpoints_batch_is_its_configs_first_value_of_the_key() {
        use super::{BadStreamBuffer, BATCH_SIZE, BATCH_SIZE_KEY};
        let endpoint_batch = |config| BATCH_SIZE.read(config);
        for (config, read) in [
            ("", None),
            ("tout=5", None),
            ("xbatch_size=1", None),
            ("batch_size", None),
            ("batch_size=2048", Some(2048)),
            ("tout=5;batch_size=1024;so_rcvbuf=1", Some(1024)),
            ("batch_size=65535", Some(65535)),
            ("batch_size=512;batch_size=0", Some(512)),
        ] {
            assert_eq!(endpoint_batch(config), Ok(read), "{config}");
        }
        for (config, value) in [
            ("batch_size=0", "0"),
            ("batch_size=", ""),
            ("batch_size=2k", "2k"),
            ("batch_size=-1", "-1"),
            ("batch_size=65536", "65536"),
        ] {
            let refused = BadStreamBuffer {
                key: BATCH_SIZE_KEY,
                value,
            };
            assert_eq!(endpoint_batch(config), Err(refused), "{config}");
        }
    }

    /// A word key reads the place of its first value among its words, none where the key is absent
    /// or has no `=`; a value that is none of the words, an empty one and another case are refused
    /// with the key and the value. Turned red by a word read off another key, a value matched by a
    /// prefix, or a refusal of a later value where the first is taken.
    #[test]
    fn a_word_key_reads_the_place_of_its_first_value() {
        use super::{BadStreamBuffer, BATCHING, BATCHING_KEY, WRITE_FILTER_SCOPE};
        for (config, read) in [
            ("", None),
            ("tout=5", None),
            ("batching", None),
            ("xbatching=off", None),
            ("batching=off", Some(0)),
            ("tout=5;batching=off;batch_size=1", Some(0)),
            ("batching=off;batching=on", Some(0)),
        ] {
            assert_eq!(BATCHING.read(config), Ok(read), "{config}");
        }
        for value in ["on", "", "OFF", "of", "offf"] {
            let config = alloc::format!("batching={value}");
            let refused = BadStreamBuffer {
                key: BATCHING_KEY,
                value,
            };
            assert_eq!(BATCHING.read(&config), Err(refused), "{config}");
        }
        for (config, read) in [
            ("write_filter_scope=session", 0),
            ("write_filter_scope=link", 1),
            ("batching=off;write_filter_scope=off", 2),
        ] {
            assert_eq!(WRITE_FILTER_SCOPE.read(config), Ok(Some(read)), "{config}");
        }
        // The words are one text: neither two of them, nor the space between them, nor nothing is a
        // word.
        for value in ["peer", "session link", " ", "", "lin", "link "] {
            let config = alloc::format!("write_filter_scope={value}");
            assert!(WRITE_FILTER_SCOPE.read(&config).is_err(), "{config}");
        }
    }

    /// A byte split gives the pieces `str::split` gives at the same ASCII byte, an empty piece for
    /// each empty run and one for an empty text. Turned red by a split that drops an empty piece
    /// or the last one.
    #[test]
    fn a_byte_split_gives_the_pieces_a_split_at_the_character_gives() {
        for text in ["", ";", "a", "a;b", ";a;;b;", "é;ü=1;;", "iface=lo;ttl=1"] {
            let by_byte: alloc::vec::Vec<&str> = super::split_byte(text, b';').collect();
            let by_char: alloc::vec::Vec<&str> = text.split(';').collect();
            assert_eq!(by_byte, by_char, "{text:?}");
            assert_eq!(
                super::split_once_byte(text, b';'),
                text.split_once(';'),
                "{text:?}"
            );
        }
    }

    /// An endpoint's config span is all after its first `#`, and a key of it is the first pair
    /// whose text before its first `=` is the key: a key only contained in a pair, a later `#`
    /// or the metadata span names nothing. Turned red by a span cut at a later `#`, or a key
    /// found inside another pair.
    #[test]
    fn a_config_key_is_read_from_the_span_after_the_first_hash() {
        use super::{config_value, endpoint_config};
        assert_eq!(endpoint_config("udp/224.0.0.224:7447"), "");
        assert_eq!(endpoint_config("udp/224.0.0.224:7447#"), "");
        assert_eq!(endpoint_config("udp/a?rel=0#iface=lo#x"), "iface=lo#x");
        fn value(endpoint: &str) -> Option<&str> {
            config_value(endpoint_config(endpoint), "iface")
        }
        assert_eq!(value("udp/224.0.0.224:7447#iface=lo"), Some("lo"));
        assert_eq!(
            value("udp/224.0.0.224:7447#ttl=1;iface=lo;iface=eth0"),
            Some("lo")
        );
        assert_eq!(value("udp/224.0.0.224:7447#iface="), Some(""));
        assert_eq!(value("udp/224.0.0.224:7447#iface"), None);
        assert_eq!(value("udp/224.0.0.224:7447#xiface=lo"), None);
        assert_eq!(value("udp/224.0.0.224:7447#ttl=iface=lo"), None);
        assert_eq!(value("udp/224.0.0.224:7447#ttl#iface=lo"), None);
        assert_eq!(value("udp/224.0.0.224:7447?iface=lo"), None);
    }

    /// The last value of a key is the one a span ends on, whatever stands between two of them, an
    /// empty value among them. Turned red by the first value answered, or by a walk that stops at
    /// an empty one.
    #[test]
    fn the_last_value_of_a_key_is_the_one_written_last() {
        use super::last_config_value;
        for (config, last) in [
            ("", None),
            ("iface=lo", None),
            ("tout", None),
            ("tout=5", Some("5")),
            ("tout=5;tout=6", Some("6")),
            ("tout=5;iface=lo;tout=6;join=x", Some("6")),
            ("tout=;tout=6", Some("6")),
            ("tout=5;tout=", Some("")),
            ("tout=5;xtout=6", Some("5")),
        ] {
            assert_eq!(last_config_value(config, "tout"), last, "{config:?}");
        }
    }

    /// A span's two buffers are read as `u32`s, each the first one written, and a span that states
    /// neither, or other keys alone, answers none. Turned red by a reading that takes the last value
    /// written, or a key's value for the other key.
    #[test]
    fn a_spans_two_buffers_are_read_as_u32s() {
        use super::{stream_buffers, StreamBuffers};
        let both = |send, receive| {
            Ok(StreamBuffers {
                send: Some(send),
                receive: Some(receive),
            })
        };
        assert_eq!(
            stream_buffers("so_sndbuf=8192;so_rcvbuf=4096"),
            both(8192, 4096)
        );
        assert_eq!(
            stream_buffers("iface=lo;so_rcvbuf=4096"),
            Ok(StreamBuffers {
                send: None,
                receive: Some(4096),
            })
        );
        assert_eq!(
            stream_buffers("so_sndbuf=1;so_sndbuf=2;so_rcvbuf=4294967295"),
            both(1, u32::MAX)
        );
        assert_eq!(stream_buffers(""), Ok(StreamBuffers::NONE));
        assert_eq!(stream_buffers("iface=lo;dscp=46"), Ok(StreamBuffers::NONE));
        assert_eq!(stream_buffers("so_rcvbuf"), Ok(StreamBuffers::NONE));
    }

    /// A buffer value upstream's parse refuses is refused with its key and its text: empty, not a
    /// decimal, negative, past a `u32`; with both refused, the receive buffer's, as upstream reads
    /// it first. Turned red by an empty value read as none, or a value cut to a `u32`.
    #[test]
    fn a_buffer_value_upstream_refuses_is_refused_with_its_key() {
        use super::{stream_buffers, BadStreamBuffer, SO_RCVBUF_KEY, SO_SNDBUF_KEY};
        let bad = |key, value| Err(BadStreamBuffer { key, value });
        assert_eq!(stream_buffers("so_sndbuf="), bad(SO_SNDBUF_KEY, ""));
        assert_eq!(stream_buffers("so_rcvbuf=big"), bad(SO_RCVBUF_KEY, "big"));
        assert_eq!(stream_buffers("so_rcvbuf=-1"), bad(SO_RCVBUF_KEY, "-1"));
        assert_eq!(
            stream_buffers("so_sndbuf=4294967296"),
            bad(SO_SNDBUF_KEY, "4294967296")
        );
        assert_eq!(
            stream_buffers("so_sndbuf=x;so_rcvbuf=y"),
            bad(SO_RCVBUF_KEY, "y")
        );
    }

    /// An endpoint's buffers lie over its kind's key by key. Turned red by a layer that takes the
    /// kind's value over the endpoint's.
    #[test]
    fn an_endpoints_buffers_lie_over_its_kinds() {
        use super::StreamBuffers;
        let own = StreamBuffers {
            send: Some(1),
            receive: None,
        };
        let kind = StreamBuffers {
            send: Some(8),
            receive: Some(9),
        };
        assert_eq!(
            own.over(kind),
            StreamBuffers {
                send: Some(1),
                receive: Some(9),
            }
        );
        assert_eq!(StreamBuffers::NONE.over(kind), kind);
        assert_eq!(own.over(StreamBuffers::NONE), own);
    }

    /// A reading written where its caller keeps it is the span's alone, whatever the place held:
    /// a batch and a refusal of an earlier span leave nothing behind. Turned red
    /// by a reading that keeps a value, a refusal or a word of what its place held.
    #[test]
    #[cfg(feature = "link-settings")]
    fn a_reading_written_in_place_is_the_span_s_alone() {
        use super::{read_link_config, read_link_config_in, LinkKey, PairRule, BATCH_KEYS};
        use core::mem::MaybeUninit;
        let earlier = read_link_config("batch_size=x;batching=off", BATCH_KEYS, PairRule::ZENOH);
        assert!(earlier.bad.is_some());
        assert!(earlier.row.unbatched);
        let mut place = MaybeUninit::new(earlier);
        let read = *read_link_config_in("batch_size=512", BATCH_KEYS, PairRule::ZENOH, &mut place);
        assert_eq!((read.row.batch, read.row.unbatched), (Some(512), false));
        assert_eq!(read.bad, None);
        assert_eq!(read.words.get(LinkKey::Batching), None);
        assert_eq!(read.words.get(LinkKey::BatchSize), Some("512"));
        assert_eq!((read.left, read.malformed), (false, false));
        assert_eq!(
            read,
            read_link_config("batch_size=512", BATCH_KEYS, PairRule::ZENOH)
        );
    }

    /// A link's span is read in one walk by upstream's rule: the first value of each key of the set
    /// into its member, a later one passed over unread; empty pairs passed over; a pair of a key
    /// outside the set and one of a key no row has told as left, with an `=` or without; a value its
    /// row refuses told as bad, that of a key with no `=` empty, the first in the table's order, while the other keys are still read;
    /// `tout` and `iface` taken whatever their values. Turned red by a reader that takes a later
    /// value, refuses a key it was not asked for as bad, stops at the first pair left or bad, or
    /// reads a key outside its set.
    #[test]
    #[cfg(all(feature = "link-settings", feature = "stream-socket-buffers"))]
    fn a_links_span_is_read_in_one_walk_of_its_keys() {
        use super::{
            read_link_config, BadStreamBuffer, LinkConfigRead, LinkConfigRow, LinkKey, LinkKeys,
            PairRule, StreamBuffers, BATCH_KEYS,
        };
        let every = BATCH_KEYS.with(LinkKey::Tout).with(LinkKey::Iface).and(
            LinkKeys::NONE
                .with(LinkKey::SoSndbuf)
                .with(LinkKey::SoRcvbuf),
        );
        let row = |send, receive, batch, unbatched| LinkConfigRow {
            buffers: StreamBuffers { send, receive },
            batch,
            unbatched,
        };
        let walk = |config, keys| {
            let read = read_link_config(config, keys, PairRule::ZENOH);
            assert!(!read.malformed, "{config}");
            (read.row, read.left, read.bad)
        };
        let full = read_link_config(
            ";so_sndbuf=1;;so_rcvbuf=2;batch_size=512;batching=off;tout=x;iface=lo",
            every,
            PairRule::ZENOH,
        );
        assert_eq!(
            (full.row, full.left, full.bad),
            (row(Some(1), Some(2), Some(512), true), false, None)
        );
        assert_eq!(full.words.get(LinkKey::Iface), Some("lo"));
        assert_eq!(full.words.get(LinkKey::Tout), Some("x"));
        assert_eq!(
            walk("batch_size=512;batch_size=x;so_sndbuf=1", BATCH_KEYS),
            (row(None, None, Some(512), false), true, None)
        );
        assert_eq!(
            read_link_config("", LinkKeys::NONE, PairRule::ZENOH),
            LinkConfigRead::default()
        );
        assert_eq!(
            walk("so_rcvbuf", every).2,
            Some(BadStreamBuffer {
                key: "so_rcvbuf",
                value: ""
            }),
            "a key with no `=` is one with no value"
        );
        for left in ["so_rcvbufx=2", "dscp=46", "batch_size=1;b"] {
            assert!(walk(left, every).1, "{left}");
        }
        assert!(walk("tout=5", LinkKeys::NONE).1);
        assert_eq!(
            walk("so_rcvbuf=big;batching=on;so_sndbuf=3;batch_size=0", every),
            (
                row(Some(3), None, None, false),
                false,
                Some(BadStreamBuffer {
                    key: "so_rcvbuf",
                    value: "big"
                })
            )
        );
        assert_eq!(
            walk("batching=on;iface=eth0", BATCH_KEYS).2,
            Some(BadStreamBuffer {
                key: "batching",
                value: "on"
            })
        );
        assert!(BATCH_KEYS.has(LinkKey::BatchSize) && !BATCH_KEYS.has(LinkKey::Tout));
    }

    /// zenoh-pico's rule: the last value of a key written twice, so an earlier refused one is not
    /// judged, and a word with no `=` malformed wherever it stands, an empty pair with nothing after
    /// it too. A key outside the set is told as left and the keys after it are read, as under
    /// zenoh's rule: zenoh-pico's own reading ends there, and loses with no word whatever was asked
    /// after it (`vendor/zenoh-pico/src/protocol/config.c` @ `if (found == false) {`). Turned red by
    /// a walk that takes the first value, ends at an unknown key, or takes a word with no `=`.
    #[test]
    fn a_span_read_by_zenoh_picos_rule_goes_on_past_an_unknown_key() {
        use super::{read_link_config, LinkKey, LinkKeys, PairRule};
        let group = LinkKeys::NONE
            .with(LinkKey::Iface)
            .with(LinkKey::Tout)
            .with(LinkKey::Join);
        let words = |config| {
            let read = read_link_config(config, group, PairRule::PICO);
            (
                read.words.get(LinkKey::Iface),
                read.words.get(LinkKey::Join),
                read.left,
            )
        };
        for (config, read) in [
            ("iface=lo;join=a|b", (Some("lo"), Some("a|b"), false)),
            ("iface=lo;", (Some("lo"), None, false)),
            ("join=a;join=b", (None, Some("b"), false)),
            (";iface=lo", (Some("lo"), None, false)),
            ("iface=lo;;join=x", (Some("lo"), Some("x"), false)),
            ("other=1;iface=lo", (Some("lo"), None, true)),
            ("iface=lo;other=1;join=x", (Some("lo"), Some("x"), true)),
            ("iface=a=b", (Some("a=b"), None, false)),
        ] {
            assert_eq!(words(config), read, "{config}");
            assert!(!read_link_config(config, group, PairRule::PICO).malformed);
        }
        for word in [
            "bare",
            ";",
            "iface=lo;bare",
            "bare;iface=lo",
            "other=1;bare",
        ] {
            assert!(
                read_link_config(word, group, PairRule::PICO).malformed,
                "{word}"
            );
            assert!(
                !read_link_config(word, group, PairRule::ZENOH).malformed,
                "{word}"
            );
        }
        // A key the build does not read is none of its links'.
        let with_ttl = pico_ttl("iface=lo;ttl=1;join=x");
        let built = LinkKey::Ttl.read_by_the_build();
        let read = (built.then_some("1"), Some("x"), !built);
        assert_eq!(with_ttl, read);
        #[cfg(feature = "link-settings")]
        {
            use super::BATCH_KEYS;
            let last = read_link_config("batch_size=0;batch_size=512", BATCH_KEYS, PairRule::PICO);
            assert_eq!((last.row.batch, last.bad), (Some(512), None));
            let first =
                read_link_config("batch_size=0;batch_size=512", BATCH_KEYS, PairRule::ZENOH);
            assert_eq!(first.row.batch, None);
            assert!(first.bad.is_some());
        }
        use crate::policy::EndpointPairRule;
        use crate::policy_binding::PolicyValue;
        assert_eq!(EndpointPairRule::Pico.rule(), PairRule::PICO);
        assert_eq!(EndpointPairRule::Zenoh.rule(), PairRule::ZENOH);
        assert_eq!(
            PairRule::OF_THE_BUILD,
            <EndpointPairRule as PolicyValue>::DEFAULT.rule()
        );
    }

    /// The group reader's keys with `ttl` among them, read by zenoh-pico's rule.
    fn pico_ttl(config: &str) -> (Option<&str>, Option<&str>, bool) {
        use super::{read_link_config, LinkKey, LinkKeys, PairRule};
        let keys = LinkKeys::NONE
            .with(LinkKey::Iface)
            .with(LinkKey::Join)
            .with(LinkKey::Ttl);
        let read = read_link_config(config, keys, PairRule::PICO);
        (
            read.words.get(LinkKey::Ttl),
            read.words.get(LinkKey::Join),
            read.left,
        )
    }

    /// A serial locator read by zenoh's rule with zenoh's keys, as upstream's serial link reads it.
    fn zenoh_serial(text: &str) -> Result<SerialLocatorText<'_>, SerialTextError<'_>> {
        read_serial_locator(text, super::ZENOH_SERIAL_KEYS, super::PairRule::ZENOH)
    }

    /// The walk that keeps no value tells a pair left, and refuses a span, where the reading of its
    /// values does, under either rule, with a key set or none: a span cut at a pair with no `=`,
    /// one with a key outside the set, one of a key written twice, an empty pair and an empty
    /// span. Turned red by an extent walk that tells a span malformed (or left) where it is not.
    #[test]
    fn the_extent_of_a_span_is_what_its_reading_tells() {
        use super::{config_extent, read_link_config, ConfigExtent, LinkKey, LinkKeys, PairRule};
        let group = LinkKeys::NONE
            .with(LinkKey::Iface)
            .with(LinkKey::Tout)
            .with(LinkKey::Join);
        for span in [
            "",
            "tout=5",
            "tout=5;",
            "iface=lo;join=a|b",
            "join=a;join=b",
            "iface=lo;bare",
            "iface=lo;bare;join=x",
            ";iface=lo",
            "iface=lo;;join=x",
            "iface=lo;ttl=1;join=x",
            "iface=a=b",
            "bare",
            "tout=5;iface=lo;join=a",
        ] {
            for keys in [group, LinkKeys::NONE] {
                for rule in [PairRule::PICO, PairRule::ZENOH] {
                    let read = read_link_config(span, keys, rule);
                    let told = ConfigExtent {
                        left: read.left,
                        malformed: read.malformed,
                    };
                    assert_eq!(config_extent(span, keys, rule), told, "{span}");
                }
            }
        }
        // A pair with no `=`: pico's rule refuses the span, zenoh's passes the pair over as left.
        let cut = "tout=5;bare";
        assert_eq!(
            config_extent(cut, group, PairRule::PICO),
            ConfigExtent {
                left: false,
                malformed: true,
            }
        );
        assert_eq!(
            config_extent(cut, group, PairRule::ZENOH),
            ConfigExtent {
                left: true,
                malformed: false,
            }
        );
    }

    /// Each row of the table a span is walked against is there where the build reads its key, in
    /// the order the rows are declared, and the build reads the keys of zenoh-pico's `tcp/` and
    /// `udp/` links whatever else it has. A key the build does not read names nothing: no reading
    /// writes it back. Turned red by a row laid out that its build does not read, one left out
    /// that it does, or a key of zenoh-pico's links left out of a build.
    #[test]
    fn the_table_of_keys_holds_the_rows_the_build_reads() {
        use super::LinkKey;
        let mut table = LinkKey::TABLE.iter();
        for (key, built) in LinkKey::DECLARED {
            assert_eq!(key.read_by_the_build(), built, "{}", key.name());
            if built {
                let row = table.next().expect("a row for each key the build reads");
                assert_eq!(*row, key);
                assert_eq!(key.written(), key.name());
            } else {
                assert_eq!(key.written(), "", "{}", key.name());
            }
        }
        assert!(
            table.next().is_none(),
            "no row past the keys the build reads"
        );
        for key in [LinkKey::Tout, LinkKey::Iface, LinkKey::Join] {
            assert!(key.read_by_the_build(), "{}", key.name());
        }
        // A value is read into the row of a link's statement by the readers of its four keys
        // alone; every other key is read by its link from the words a walk took.
        for key in LinkKey::TABLE {
            let read = matches!(
                key,
                LinkKey::SoSndbuf | LinkKey::SoRcvbuf | LinkKey::BatchSize | LinkKey::Batching
            );
            let mut row = super::LinkConfigRow::default();
            assert_eq!(
                key.read_into(&mut row, "1").is_some(),
                read,
                "{}",
                key.name()
            );
        }
    }

    /// Of every key there is, an endpoint's text shows the value of those the build reads that hold
    /// no secret, and of no other. Turned red by a secret judged to be none
    /// (`LinkKey::shows_its_value`), or by a key shown in a build that does not read it.
    #[test]
    #[cfg(feature = "alloc")]
    fn the_text_of_an_endpoint_shows_the_value_of_each_key_known_to_hold_no_secret() {
        use super::LinkKey;
        const SECRETS: [&str; 3] = [
            "listen_private_key_base64",
            "connect_private_key_base64",
            "psk",
        ];
        for (key, built) in LinkKey::DECLARED {
            let name = key.name();
            let shown = alloc::format!(
                "{}",
                crate::endpoint::ShownEndpoint(&alloc::format!("tls/h:1#{name}=VALUE;tout=5"))
            );
            let value = if built && !SECRETS.contains(&name) {
                "VALUE"
            } else {
                "<5 bytes>"
            };
            assert_eq!(shown, alloc::format!("tls/h:1#{name}={value};tout=5"));
        }
    }

    /// The names of the keys the build reads are one text, each after the one before and a NUL,
    /// in the order of its table, so the table holds no address of a name. Turned red by a name
    /// read from a text of its own, or out of the table's order.
    #[test]
    fn the_names_of_the_keys_are_cut_from_one_text_in_the_order_of_the_table() {
        use super::LinkKey;
        let mut next: Option<*const u8> = None;
        for (key, built) in LinkKey::DECLARED {
            if !built {
                continue;
            }
            let name = key.written();
            assert_eq!(name, key.name());
            if let Some(at) = next {
                assert_eq!(name.as_ptr(), at, "{name}");
            }
            next = Some(name.as_ptr().wrapping_add(name.len() + 1));
        }
        assert!(next.is_some(), "the build reads no key");
    }

    /// A build with none of the capabilities that read keys beyond zenoh-pico's reads the keys of
    /// pico's `tcp/` and `udp/` links and, where it reads a group's, those alone; a pair of any
    /// other key is one no link reads, passed over by either rule, its value taken by neither. Turned red by a key of a capability the build does not
    /// have laid out in its table.
    #[test]
    #[cfg(not(any(
        feature = "link-settings",
        feature = "stream-socket-buffers",
        feature = "carries-tls-material-at-link",
        feature = "transport-link-serial",
        feature = "transport-link-raweth",
        feature = "quic-tuning-keys"
    )))]
    fn a_build_without_a_links_capabilities_reads_picos_keys_alone() {
        use super::{read_link_config, LinkKey, LinkKeys, PairRule, BATCH_KEYS, GROUP_KEYS};
        let group: &[&str] = if GROUP_KEYS {
            &["ttl", "bind", "dscp"]
        } else {
            &[]
        };
        assert!(LinkKey::TABLE
            .iter()
            .map(|key| key.written())
            .eq(["tout", "iface", "join"]
                .into_iter()
                .chain(group.iter().copied())));
        let rate_then_tout = LinkKeys::NONE.with(LinkKey::Baudrate).with(LinkKey::Tout);
        let pico = read_link_config("baudrate=9600;tout=5", rate_then_tout, PairRule::PICO);
        assert!(pico.left);
        assert_eq!(
            (
                pico.words.get(LinkKey::Baudrate),
                pico.words.get(LinkKey::Tout)
            ),
            (None, Some("5"))
        );
        let zenoh = read_link_config(
            "batch_size=512;tout=5",
            BATCH_KEYS.with(LinkKey::Tout),
            PairRule::ZENOH,
        );
        assert!(zenoh.left);
        assert_eq!(zenoh.row.batch, None);
        assert_eq!(zenoh.words.get(LinkKey::Tout), Some("5"));
    }

    /// The address and config a locator's parts are written as, after `serial/`.
    fn written(read: &SerialLocatorText<'_>) -> FixedText<128> {
        let mut out = FixedText::new();
        write_serial_address_with_config(&mut out, read.address, read.baudrate, read.options);
        out
    }

    #[test]
    #[cfg(feature = "transport-link-serial")]
    fn a_serial_locator_is_read_without_a_heap_and_written_back_as_it_was() {
        for text in [
            "serial//dev/ttyUSB0#baudrate=115200",
            "serial/12.13#baudrate=9600",
            "serial//dev/ttyS1#baudrate=9600;exclusive=false",
            "serial//dev/ttyS1#baudrate=9600;tout=1000",
            "serial//dev/ttyS1#baudrate=9600;exclusive=false;tout=1;release_on_close=false",
        ] {
            let read = zenoh_serial(text).expect(text);
            let body = text.strip_prefix("serial/").expect(text);
            assert_eq!(written(&read).finish(), Ok(body), "{text}");
        }
    }

    #[test]
    #[cfg(feature = "transport-link-serial")]
    fn the_reader_takes_the_address_baudrate_and_options_apart() {
        use super::{SerialAddress, SERIAL_DEFAULT_BAUDRATE};
        assert_eq!(
            zenoh_serial("serial//dev/ttyUSB0?prio=1#baudrate=115200;tout=7"),
            Ok(SerialLocatorText {
                address: SerialAddress::Device("/dev/ttyUSB0"),
                baudrate: 115_200,
                options: SerialOptions {
                    timeout_us: 7,
                    ..SerialOptions::UPSTREAM
                },
                metadata: "prio=1",
                malformed: false,
            })
        );
        assert_eq!(
            zenoh_serial("serial/3.4").map(|read| (read.address, read.baudrate)),
            Ok((
                SerialAddress::Pins { tx: 3, rx: 4 },
                SERIAL_DEFAULT_BAUDRATE
            ))
        );
    }

    #[test]
    fn a_locator_without_a_baudrate_is_written_with_the_default_one() {
        let read = zenoh_serial("serial//dev/ttyUSB0").expect("no config");
        assert_eq!(written(&read).finish(), Ok("/dev/ttyUSB0#baudrate=9600"));
    }

    #[test]
    fn what_is_not_a_serial_locator_is_refused_with_its_reason() {
        assert_eq!(
            zenoh_serial("tcp/127.0.0.1:7447"),
            Err(SerialTextError::NotSerialScheme)
        );
        assert_eq!(
            zenoh_serial("serial"),
            Err(SerialTextError::NotSerialScheme)
        );
        assert_eq!(
            zenoh_serial("serial/#baudrate=9600"),
            Err(SerialTextError::EmptyAddress)
        );
        // A rate is read where the build has a `serial/` link.
        #[cfg(feature = "transport-link-serial")]
        assert_eq!(
            zenoh_serial("serial//dev/ttyUSB0#baudrate=0"),
            Err(SerialTextError::BadNumber("0"))
        );
        assert_eq!(
            zenoh_serial("serial/1.x#baudrate=9600"),
            Err(SerialTextError::BadNumber("x"))
        );
        // A malformed key upstream alone reads takes its default; the baud rate does not.
        assert_eq!(
            zenoh_serial("serial//dev/ttyUSB0#tout=soon").map(|read| read.options),
            Ok(SerialOptions::UPSTREAM)
        );
    }

    /// By zenoh-pico's rule a serial locator is read with the rate alone, the last one written, so
    /// zenoh's options keep their defaults
    /// (`vendor/zenoh-pico/include/zenoh-pico/link/config/serial.h` @
    /// `#define SERIAL_CONFIG_BAUDRATE_STR "baudrate"`); a word with no `=` is malformed. Turned red
    /// by a reader that takes a key's first value or zenoh's options under pico's rule.
    #[test]
    #[cfg(feature = "transport-link-serial")]
    fn by_picos_rule_a_serial_locator_reads_its_last_rate_alone() {
        use super::{LinkKey, LinkKeys, PairRule};
        let pico = |text| {
            read_serial_locator(text, LinkKeys::NONE.with(LinkKey::Baudrate), PairRule::PICO)
        };
        let read = pico("serial//dev/ttyS0#baudrate=1200;exclusive=false;baudrate=9600;tout=1")
            .expect("a serial locator");
        assert_eq!(read.baudrate, 9600);
        assert_eq!(read.options, SerialOptions::UPSTREAM);
        assert!(!read.malformed);
        assert!(pico("serial//dev/ttyS0#baudrate").is_ok_and(|read| read.malformed));
        assert_eq!(
            zenoh_serial("serial//dev/ttyS0#baudrate=1200;baudrate=9600;exclusive=false")
                .map(|read| (read.baudrate, read.options.exclusive)),
            Ok((1200, false)),
            "CONTROL: zenoh's rule takes the first rate and reads its options"
        );
    }

    /// A unixpipe locator is read without a heap and written back as it was: the path, and the
    /// mask when one is named. Turned red by a reader or a writer that drifts from the other.
    #[test]
    fn a_unixpipe_locator_is_read_without_a_heap_and_written_back_as_it_was() {
        for text in [
            "unixpipe//tmp/wz.pipe",
            "unixpipe/rel.pipe",
            "unixpipe//tmp/wz.pipe#file_mask=416",
        ] {
            let read = read_unixpipe_locator(text).expect(text);
            let mut out = FixedText::<64>::new();
            write_unixpipe_path_with_config(&mut out, read.path, read.file_mask);
            assert_eq!(
                out.finish(),
                Ok(text.strip_prefix("unixpipe/").expect(text)),
                "{text}"
            );
        }
    }

    /// A build reads the rows where it reads a key that has one, and no build compiles the reading
    /// without one. Turned red by a set of the build that leaves out a key of its table, or a row's
    /// key left out of `ROW_KEYS`'s.
    #[test]
    fn a_build_reads_rows_where_it_reads_a_key_of_one() {
        let reads = super::ROW_KEYS.iter().any(|key| key.read_by_the_build());
        assert_eq!(super::READS_ROWS, reads);
        let read =
            super::read_link_config("batch_size=512", super::BATCH_KEYS, super::PairRule::ZENOH);
        assert_eq!(read.row.batch.is_some(), cfg!(feature = "link-settings"));
    }

    /// A reading of a few keys keeps the word of each at its row among them, as a reading of every
    /// key takes it (the last of a key given twice where the rule takes the last), none of a key
    /// it was not asked for, and reads their row alike. Turned red by a word written at its key's
    /// row of the build's table rather than at its row among the keys kept (`walk_pairs`), which the
    /// few rows have no room for.
    #[cfg(feature = "link-times")]
    #[test]
    fn a_reading_of_a_few_keys_keeps_their_words_alone() {
        use super::{read_link_config, LinkKey, PairRule, PickedWords, BATCH_KEYS, RETRY_KEYS};
        const KEYS: u64 = BATCH_KEYS.and(RETRY_KEYS).bits();
        let keys = BATCH_KEYS.and(RETRY_KEYS);
        let config =
            "batch_size=512;retry_period_max_ms=9;retry_period_init_ms=5;batching=off;batch_size=1024";
        for rule in [PairRule::PICO, PairRule::ZENOH] {
            let mut picked = PickedWords::<KEYS, 5>::new();
            let rows = picked.read_in(config, rule);
            let whole = read_link_config(config, keys, rule);
            for key in [
                LinkKey::BatchSize,
                LinkKey::Batching,
                LinkKey::RetryPeriodInitMs,
                LinkKey::RetryPeriodMaxMs,
                LinkKey::RetryPeriodIncreaseFactor,
            ] {
                assert_eq!(picked.get(key), whole.words.get(key), "{key:?}");
            }
            assert_eq!(picked.get(LinkKey::SoSndbuf), None, "a key not asked for");
            assert_eq!(rows, (whole.row, whole.bad));
        }
        // A span of nothing states nothing, as one that holds a separator alone does.
        for config in ["", ";"] {
            let mut picked = PickedWords::<KEYS, 5>::new();
            let rows = picked.read_in(config, PairRule::ZENOH);
            assert_eq!(rows, (super::LinkConfigRow::default(), None), "{config:?}");
            assert_eq!(picked, PickedWords::new(), "{config:?}");
            let whole = read_link_config(config, keys, PairRule::ZENOH);
            assert!(!whole.left, "{config:?}");
        }
        // A value a row refuses is told as it is of a reading of every key, and states nothing.
        let refused = "batching=on;batch_size=0;retry_period_init_ms=5";
        let rows = PickedWords::<KEYS, 5>::new().read_in(refused, PairRule::ZENOH);
        let whole = read_link_config(refused, keys, PairRule::ZENOH);
        assert_eq!(rows, (whole.row, whole.bad));
        assert_eq!(
            rows.1.map(|bad| (bad.key, bad.value)),
            Some((super::BATCH_SIZE_KEY, "0")),
            "the first refused in the table's order, not the span's"
        );
        let mut picked = PickedWords::<KEYS, 5>::new();
        picked.read_in(config, PairRule::PICO);
        assert_eq!(
            (
                picked.get(LinkKey::BatchSize),
                picked.get(LinkKey::RetryPeriodInitMs)
            ),
            (Some("1024"), Some("5")),
            "CONTROL: the words were taken, the last of a key given twice"
        );
    }

    /// The reader takes the path, the first `file_mask` of the config span (never of the
    /// metadata) and the metadata apart. Turned red by a reader that reads the mask out of the
    /// metadata, takes the last of two, or keeps a separator in the path.
    #[test]
    fn the_unixpipe_reader_takes_the_path_mask_and_metadata_apart() {
        assert_eq!(
            read_unixpipe_locator(
                "unixpipe//tmp/wz.pipe?file_mask=1#iface=x;file_mask=416;file_mask=7"
            ),
            Ok(UnixpipeLocatorText {
                path: "/tmp/wz.pipe",
                file_mask: Some(416),
                metadata: "file_mask=1",
            })
        );
        assert_eq!(
            read_unixpipe_locator("unixpipe//tmp/wz.pipe#file_mask=").map(|read| read.file_mask),
            Ok(None)
        );
    }

    /// What is not a unixpipe locator is refused with its reason. Turned red by a reader that
    /// takes another scheme, an empty path, or a mask that is no decimal `u32`.
    #[test]
    fn what_is_not_a_unixpipe_locator_is_refused_with_its_reason() {
        assert_eq!(
            read_unixpipe_locator("unixsock//tmp/wz.sock"),
            Err(UnixpipeTextError::NotUnixpipeScheme)
        );
        assert_eq!(
            read_unixpipe_locator("unixpipe"),
            Err(UnixpipeTextError::NotUnixpipeScheme)
        );
        assert_eq!(
            read_unixpipe_locator("unixpipe/#file_mask=416"),
            Err(UnixpipeTextError::EmptyPath)
        );
        assert_eq!(
            read_unixpipe_locator("unixpipe//tmp/p#file_mask=0o600"),
            Err(UnixpipeTextError::BadFileMask("0o600"))
        );
    }
}

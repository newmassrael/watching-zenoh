#!/usr/bin/env python3
# SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
# SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
"""R3703 (no register item) — anonymise a real packet capture so it can be
committed to `captures/corpus/`, and hold the corpus to having been anonymised.

The citation is `no register item`: the corpus answers a consumer's claim on the
zenoh verdict (`docs/flow-zenoh-verdict.md` §6), which the open-debt register
does not carry.

## Why this exists

The zenoh verdict's calibration corpus (`docs/flow-zenoh-verdict.md` §6) holds
REAL captures: real devices on a LAN for the protocols that are not zenoh, real
zenoh 1.10.1 for the ones that are. The repository is public, and a real
capture carries the identities of the devices and people on the network it was
taken on: MAC and IP addresses, host names, service instance names, UUIDs,
user agents. The owner's decision (2026-10-26) is to commit them after those
are replaced, keeping the payload layout, because the corpus measures how the
bytes READ and that depends on the layout and not on the names.

## What it keeps and what it replaces

* Every length. A replaced name, value or address has the length of the
  original, so every framing unit is as long as it was, a DNS compression
  pointer still points at the same offset, and a reading the verdict weighs is
  the reading the real bytes gave.
* Ethernet MACs and IPv4/IPv6 unicast addresses map, consistently within the
  file, to locally administered MACs and the documentation ranges
  (192.0.2.0/24, 198.51.100.0/24, 203.0.113.0/24, 2001:db8::/32, and fe80::N
  for link-local). Multicast, broadcast, unspecified and loopback addresses are
  kept: they name a group or a scope, not a device. Checksums are recomputed.
* Timestamps are rebased so the first packet is at 2026-01-01T00:00:00Z; the
  spacing between packets is kept.
* Payloads are scrubbed by a parser per protocol, chosen by UDP port:
  DNS (53), mDNS (5353) and LLMNR (5355) replace every name label that is not
  a service label (leading `_`) or a standard one (`local`, `arpa`, ...), map
  the addresses in A and AAAA records, keep TXT keys and replace their values,
  and zero the data of record types this parser does not read; SSDP (1900)
  keeps the start line and the values of the standard headers and replaces the
  other values character for character; NTP (123) zeroes the reference id;
  DHCPv4 (67, 68) maps the addresses of the BOOTP header and of the address
  options, maps the client's MAC (`chaddr`, an Ethernet client id), scrubs
  host, domain and FQDN names as DNS labels and the vendor and user class as
  values, keeps the options that are numbers or protocol vocabulary, and
  zeroes the data of every other option (vendor-specific, relay agent, DUID,
  routes); WS-Discovery (3702) keeps the XML markup, the namespace
  declarations and the URIs of the protocol's own vocabulary (actions, the
  well-known `To`), and replaces every other element text and attribute value
  character for character, which takes endpoint UUIDs, scopes, types and the
  addresses in `XAddrs`.
  A capture of the capturer's own traffic (`--scope own`: loopback, or
  containers the capturer started on a network of its own) also admits TCP
  and UDP on any port with the payload as it is, because every payload is
  what the capturer chose to send; its addresses are mapped all the same.
* QUIC, in a capture of the capturer's own traffic. An Initial packet is
  protected under keys anyone derives from the capture (RFC 9001 §5.2), and
  the client's carry a ClientHello whose `server_name` names a host, so the
  Initials are opened (`quic_initial.py`, versions 1 and 2), every label of
  every server name is replaced as a DNS label is, and the packet is
  protected again at its length, packet number and with a valid tag. A
  connection whose ClientHello the capture does not hold whole has its
  Initials dropped. Every other packet of a flow a verified Initial was seen
  on is kept as it is: only its two endpoints hold its keys.
* A name of a single label (an LLMNR query, a TLS server name) names a host
  and is replaced; only the last label of a longer name is kept as its
  top-level domain.
* A packet of any other protocol, or one a parser cannot read, is DROPPED and
  counted by reason in the report. Dropping is honest where a guess is not: a
  payload kept unscrubbed could carry an identity, and a payload replaced
  wholesale would read differently from the real one.

## The leak check

After writing, every original unicast MAC and IP address (as bytes) and every
replaced name or value of `LEAK_MIN` or more characters (as bytes, either case)
is searched for in the output file and in the plaintext of every QUIC Initial
it holds, with any words given as `--forbid`. A hit refuses the output:
nothing is written and the exit code is 1.

## Usage

  capture_anonymise.py --in RAW.pcap --out CORPUS.pcap --scope lan|own
                       [--forbid WORD ...] [--report REPORT.json]
  capture_anonymise.py --verify-corpus captures/corpus
  capture_anonymise.py --selftest

`--verify-corpus` holds every file the manifest lists to being a FIXED POINT:
anonymised again under its `scope`, it does not change. The tool leaves what it
wrote as it is (documentation addresses, its own MACs and name tokens, scrubbed
values), so a file that changes holds something the tool would have replaced,
which is what a raw capture committed by mistake looks like. A `.pcap` the
manifest does not list fails as well.

The input is a classic pcap with LINKTYPE_ETHERNET (what `tcpdump -w` writes on
an Ethernet, a Wi-Fi interface in managed mode, or `lo`).
"""

import argparse
import ipaddress
import json
import os
import pathlib
import struct
import sys

sys.path.insert(0, str(pathlib.Path(__file__).resolve().parent))
import quic_initial  # noqa: E402

LINKTYPE_ETHERNET = 1
REBASE_EPOCH = 1767225600  # 2026-01-01T00:00:00Z
# The thirty days after it, where an anonymised file's clock lives.
REBASE_WINDOW = 30 * 86400

ETH_IPV4 = 0x0800
ETH_IPV6 = 0x86DD
PROTO_TCP = 6
PROTO_UDP = 17

DNS_PORTS = {53, 5353, 5355}
SSDP_PORT = 1900
NTP_PORT = 123
DHCP_PORTS = {67, 68}
WSD_PORT = 3702

# DHCP: where the options start, after the fixed BOOTP header and the magic
# cookie (RFC 2131 §3).
DHCP_OPTIONS = 240
DHCP_COOKIE = b"\x63\x82\x53\x63"
# Options whose data is a list of IPv4 addresses (RFC 2132): router, time
# server, name server, DNS server, log server, broadcast address, NIS and NTP
# servers, NetBIOS name server, requested address, server identifier.
DHCP_ADDRESS_OPTIONS = {3, 4, 5, 6, 7, 28, 41, 42, 44, 45, 50, 54}
# Options whose data is protocol vocabulary or a number: subnet mask, MTU,
# lease and renewal times, message type, the parameter request list, the
# maximum message size, overload, auto-configure, rapid commit and the
# IPv6-only preference.
DHCP_KEEP_OPTIONS = {1, 26, 51, 52, 53, 55, 57, 58, 59, 80, 108, 116}

# WS-Discovery: the URI prefixes of its own vocabulary (actions, the
# well-known `To`, the SOAP envelope), kept wherever they stand as a value.
WSD_KEEP_URIS = (
    b"http://schemas.xmlsoap.org/",
    b"http://docs.oasis-open.org/",
    b"http://www.w3.org/",
    b"urn:docs-oasis-open-org:",
    b"urn:schemas-xmlsoap-org:",
)

# The shortest replaced value the leak check searches for. A shorter string
# turns up by chance in any binary file, and a check that always fires is one
# nobody reads.
LEAK_MIN = 4

# The documentation ranges addresses map into (RFC 5737), in the order used.
DOC_V4_NETS = (b"\xc0\x00\x02", b"\xc6\x33\x64", b"\xcb\x00\x71")

# Labels that name a protocol or a tree rather than a device.
STANDARD_LABELS = {
    b"local", b"arpa", b"in-addr", b"ip6", b"home", b"lan", b"localdomain",
}

# SSDP headers whose values are protocol vocabulary, compared case-insensitively.
SSDP_KEEP = {b"host", b"man", b"mx", b"st", b"nt", b"nts", b"cache-control", b"ext"}


class Refused(Exception):
    """A packet this tool will not keep, with the reason it is counted under."""


def checksum16(data):
    if len(data) % 2:
        data += b"\0"
    total = sum(struct.unpack("!%dH" % (len(data) // 2), data))
    while total >> 16:
        total = (total & 0xFFFF) + (total >> 16)
    return (~total) & 0xFFFF


class Maps:
    """The replacements of one file, so a value maps the same way every time."""

    def __init__(self):
        self.mac = {}
        self.v4 = {}
        self.v6 = {}
        self.labels = {}
        self.originals = set()
        self.quic = Quic()

    def mac_of(self, mac):
        if mac[0] & 1 or mac == b"\0" * 6:
            return mac  # group or broadcast, or the all-zero loopback MAC
        if mac[:4] == b"\x02\0\0\0":
            return mac  # already one of this tool's
        if mac not in self.mac:
            n = len(self.mac) + 1
            self.mac[mac] = bytes([0x02, 0, 0, 0, (n >> 8) & 0xFF, n & 0xFF])
            self.originals.add(mac)
        return self.mac[mac]

    def v4_of(self, raw):
        addr = ipaddress.IPv4Address(raw)
        if (
            addr.is_multicast
            or addr.is_loopback
            or addr.is_unspecified
            or raw == b"\xff\xff\xff\xff"
            or raw[3] == 255
            or raw[:3] in DOC_V4_NETS
        ):
            return raw
        if raw not in self.v4:
            n = len(self.v4)
            if n >= 3 * 254:
                raise Refused("too_many_ipv4_hosts")
            self.v4[raw] = DOC_V4_NETS[n // 254] + bytes([n % 254 + 1])
            self.originals.add(raw)
        return self.v4[raw]

    def v6_of(self, raw):
        addr = ipaddress.IPv6Address(raw)
        if addr.is_multicast or addr.is_loopback or addr.is_unspecified:
            return raw
        if raw[:4] == b"\x20\x01\x0d\xb8" or (raw[:2] == b"\xfe\x80" and raw[2:14] == b"\0" * 12):
            return raw  # already one of this tool's
        if raw not in self.v6:
            n = len(self.v6) + 1
            if addr.is_link_local:
                self.v6[raw] = b"\xfe\x80" + b"\0" * 12 + struct.pack("!H", n)
            else:
                self.v6[raw] = b"\x20\x01\x0d\xb8" + b"\0" * 10 + struct.pack("!H", n)
            self.originals.add(raw)
        return self.v6[raw]

    def label_of(self, label):
        """A label of the same length, the same one for the same original."""
        key = label.lower()
        if key not in self.labels:
            token = b"n" + str(len(self.labels) + 1).encode()
            if len(token) > len(label):
                token = b""
            self.labels[key] = token + b"x" * (len(label) - len(token))
            if len(label) >= LEAK_MIN:
                self.originals.add(key)
        return self.labels[key]


def keep_label(label):
    if label.startswith(b"_") or label.lower() in STANDARD_LABELS:
        return True
    # A token this tool wrote (`n12xx`, `xxx`): re-reading an anonymised file
    # leaves it as it is.
    body = label.rstrip(b"x")
    return body == b"" or (body[:1] == b"n" and body[1:].isdigit())


def scrub_name(msg, pos, maps, out):
    """Scrub the name at `pos` in place in `out`; return the offset after it."""
    jumps = 0
    end = None
    first = True
    while True:
        if pos >= len(msg):
            raise Refused("dns_name_truncated")
        length = msg[pos]
        if length == 0:
            return end if end is not None else pos + 1
        if length & 0xC0 == 0xC0:
            if pos + 1 >= len(msg):
                raise Refused("dns_name_truncated")
            if end is None:
                end = pos + 2
            jumps += 1
            if jumps > 64:
                raise Refused("dns_pointer_loop")
            target = ((length & 0x3F) << 8) | msg[pos + 1]
            if target >= pos and end == pos + 2:
                # A pointer forward is legal but never seen; refusing it keeps
                # the walk from scrubbing bytes that are not a name.
                raise Refused("dns_pointer_forward")
            pos = target
            continue
        if length & 0xC0:
            raise Refused("dns_label_type")
        label = bytes(msg[pos + 1 : pos + 1 + length])
        if len(label) != length:
            raise Refused("dns_name_truncated")
        # The last label of a name of two or more is its top-level domain,
        # which names a registry and not a device; the one label of a
        # single-label name (an LLMNR query) names the host.
        last = pos + 1 + length < len(msg) and msg[pos + 1 + length] == 0
        tld = last and not first and label.isalpha() and len(label) <= 6
        if end is None and not keep_label(label) and not tld:
            # Only labels the walk reaches before its first pointer are this
            # name's own bytes; the rest belong to an earlier name, which was
            # scrubbed where it stood.
            out[pos + 1 : pos + 1 + length] = maps.label_of(label)
        first = False
        pos += 1 + length


def scrub_hostname(name, maps):
    """A dotted host name (a TLS `server_name`) scrubbed label by label as
    `scrub_name` scrubs a DNS name. The last label of a name of two or more
    is its top-level domain and is kept; the one label of a single-label name
    names the host."""
    labels = name.split(b".")
    out = []
    for i, label in enumerate(labels):
        tld = 0 < i == len(labels) - 1 and label.isalpha() and len(label) <= 6
        out.append(label if not label or keep_label(label) or tld else maps.label_of(label))
    return b".".join(out)


def assemble(pieces):
    """The bytes of a stream from offset 0 up to its first gap, out of the
    pieces {offset: bytes} a capture holds of it."""
    out = bytearray()
    while True:
        more = None
        for off, data in pieces.items():
            if off <= len(out) < off + len(data):
                more = data[len(out) - off :]
                break
        if more is None:
            return bytes(out)
        out += more


class Quic:
    """The QUIC connections of one capture of the capturer's own traffic.

    An Initial packet is protected under keys anyone derives from the
    capture (RFC 9001 §5.2), and the client's carry its ClientHello, whose
    `server_name` names a host. The prescan reads every Initial
    (`quic_initial.Reader`, in capture order), assembles each client's
    Initial CRYPTO stream and plans the replacement of every host name in
    its ClientHello; the main pass opens the same packets, writes the
    replacements into their CRYPTO frames and protects them again, so each
    keeps its length, packet number and a valid tag.

    A connection whose ClientHello the capture does not hold whole is
    unreadable: its Initials are DROPPED, because a name in the missing part
    could not be found. Every other datagram of a UDP flow a verified Initial
    was seen on is kept as it is: its packets are protected under keys only
    the two endpoints hold."""

    def __init__(self):
        self.reader = quic_initial.Reader()
        self.flows = set()
        self.crypto = {}
        self.patches = {}
        self.unreadable = {}
        self.initials = 0
        self.names = 0

    def observe(self, flow, payload):
        found = self.reader.datagram(payload)
        if found:
            self.flows.add(flow)
        for initial in found:
            if initial.side != quic_initial.CLIENT:
                continue
            key = (initial.version, initial.odcid)
            pieces = self.crypto.setdefault(key, {})
            try:
                frames = initial.crypto_frames()
            except quic_initial.Malformed:
                self.unreadable[key] = "quic_initial_frames"
                continue
            for off, at, n in frames:
                pieces.setdefault(off, initial.plaintext[at : at + n])

    def plan(self, maps):
        for key, pieces in self.crypto.items():
            if key in self.unreadable:
                continue
            stream = assemble(pieces)
            try:
                names = quic_initial.client_hello_server_names(stream)
            except quic_initial.Incomplete:
                self.unreadable[key] = "quic_client_hello_incomplete"
                continue
            except (quic_initial.Malformed, IndexError):
                self.unreadable[key] = "quic_client_hello_malformed"
                continue
            patches = []
            for off, n in names:
                name = stream[off : off + n]
                new = scrub_hostname(name, maps)
                if new != name:
                    patches.append((off, new))
            self.patches[key] = patches
            self.names += len(names)

    def rewrite(self, flow, payload):
        """The payload with its client Initials carrying the planned names,
        or None for a datagram of a flow that is not QUIC."""
        if flow not in self.flows:
            return None
        out = bytearray(payload)
        for initial in self.reader.datagram(payload):
            key = (initial.version, initial.odcid)
            if key in self.unreadable:
                raise Refused(self.unreadable[key])
            self.initials += 1
            if initial.side != quic_initial.CLIENT:
                continue
            plain = bytearray(initial.plaintext)
            for off, at, n in initial.crypto_frames():
                for poff, new in self.patches.get(key, ()):
                    lo, hi = max(off, poff), min(off + n, poff + len(new))
                    if lo < hi:
                        plain[at + lo - off : at + hi - off] = new[lo - poff : hi - poff]
            if plain != initial.plaintext:
                out[initial.start : initial.end] = quic_initial.protect(initial, bytes(plain))
        return bytes(out)


def scrub_value(value):
    """Same length, same character classes, none of the characters."""
    out = bytearray()
    for b in value:
        if 0x30 <= b <= 0x39:
            out.append(0x30)
        elif 0x41 <= b <= 0x5A or 0x61 <= b <= 0x7A:
            out.append(0x78)
        elif b in (0x20, 0x2D, 0x2E, 0x2F, 0x3A, 0x3B, 0x3D, 0x2C):
            out.append(b)
        else:
            out.append(0x78)
    return bytes(out)


def scrub_dns(payload, maps):
    msg = bytes(payload)
    out = bytearray(payload)
    if len(msg) < 12:
        raise Refused("dns_short")
    qd, an, ns, ar = struct.unpack("!4H", msg[4:12])
    pos = 12
    for _ in range(qd):
        pos = scrub_name(msg, pos, maps, out) + 4
    for _ in range(an + ns + ar):
        pos = scrub_name(msg, pos, maps, out)
        if pos + 10 > len(msg):
            raise Refused("dns_rr_truncated")
        rtype, _cls, _ttl, rdlen = struct.unpack("!HHIH", msg[pos : pos + 10])
        rd = pos + 10
        if rd + rdlen > len(msg):
            raise Refused("dns_rr_truncated")
        if rtype == 1 and rdlen == 4:
            out[rd : rd + 4] = maps.v4_of(msg[rd : rd + 4])
        elif rtype == 28 and rdlen == 16:
            out[rd : rd + 16] = maps.v6_of(msg[rd : rd + 16])
        elif rtype in (2, 5, 12):  # NS, CNAME, PTR
            scrub_name(msg, rd, maps, out)
        elif rtype == 33 and rdlen >= 7:  # SRV: priority, weight, port, target
            scrub_name(msg, rd + 6, maps, out)
        elif rtype == 16:  # TXT: character strings
            i = rd
            while i < rd + rdlen:
                n = msg[i]
                s = msg[i + 1 : i + 1 + n]
                eq = s.find(b"=")
                value = s[eq + 1 :] if eq >= 0 else s
                start = i + 2 + eq if eq >= 0 else i + 1
                out[start : i + 1 + n] = scrub_value(value)
                if len(value) >= LEAK_MIN:
                    maps.originals.add(value.lower())
                i += 1 + n
        elif rtype == 47:  # NSEC: next domain name, then a type bitmap
            scrub_name(msg, rd, maps, out)
        elif rtype == 41:  # OPT: options may carry a client subnet
            out[rd : rd + rdlen] = b"\0" * rdlen
        else:
            out[rd : rd + rdlen] = b"\0" * rdlen
        pos = rd + rdlen
    return bytes(out)


def scrub_ssdp(payload, maps):
    lines = payload.split(b"\r\n")
    if not lines or not (
        lines[0].startswith(b"NOTIFY ")
        or lines[0].startswith(b"M-SEARCH ")
        or lines[0].startswith(b"HTTP/1.1 ")
    ):
        raise Refused("ssdp_start_line")
    out = [lines[0]]
    for line in lines[1:]:
        colon = line.find(b":")
        if colon < 0:
            out.append(scrub_value(line))
            continue
        name, value = line[:colon], line[colon + 1 :]
        keep = name.strip().lower() in SSDP_KEEP and b"uuid:" not in value.lower()
        if not keep:
            if len(value.strip()) >= 4:
                maps.originals.add(value.strip().lower())
            value = scrub_value(value)
        out.append(name + b":" + value)
    return b"\r\n".join(out)


def scrub_ntp(payload, maps):
    if len(payload) < 48:
        raise Refused("ntp_short")
    out = bytearray(payload)
    out[12:16] = b"\0\0\0\0"
    return bytes(out)


def scrub_text(text, maps):
    """A free-text field: same length, none of the characters, and the
    original held for the leak check."""
    if len(text) >= LEAK_MIN:
        maps.originals.add(text.lower())
    return scrub_value(text)


def scrub_dns_names(data, maps):
    """A run of DNS names in wire form, compressed against the run itself
    (DHCP's domain search list, RFC 3397). A run this cannot walk is zeroed."""
    out = bytearray(data)
    pos = 0
    try:
        while pos < len(data):
            pos = scrub_name(data, pos, maps, out)
    except Refused:
        return b"\0" * len(data)
    return bytes(out)


def scrub_dhcp_option(code, data, maps):
    if code in DHCP_ADDRESS_OPTIONS and len(data) % 4 == 0:
        return b"".join(maps.v4_of(data[i : i + 4]) for i in range(0, len(data), 4))
    if code in DHCP_KEEP_OPTIONS:
        return data
    if code in (12, 15):  # host name, domain name
        return scrub_hostname(data.rstrip(b"\0"), maps).ljust(len(data), b"\0")
    if code == 61 and len(data) == 7 and data[0] == 1:  # client id: an Ethernet MAC
        return data[:1] + maps.mac_of(data[1:])
    if code == 81 and len(data) >= 3:  # client FQDN: flags, two rcodes, name
        name = data[3:]
        if data[0] & 0x04:  # the name is in DNS wire form
            return data[:3] + scrub_dns_names(name, maps)
        return data[:3] + scrub_hostname(name, maps)
    if code == 119:  # domain search list
        return scrub_dns_names(data, maps)
    if code in (60, 77):  # vendor class, user class: text that names a model
        return scrub_text(data, maps)
    # Vendor-specific information, relay agent information, a DUID, static
    # routes and every option this parser does not read: zeroed, as DNS zeroes
    # the data of a record type it does not read.
    return b"\0" * len(data)


def scrub_dhcp(payload, maps):
    """DHCPv4 (RFC 2131): the fixed BOOTP header, then the options after the
    magic cookie, each kept at its length."""
    if len(payload) < DHCP_OPTIONS or payload[DHCP_OPTIONS - 4 : DHCP_OPTIONS] != DHCP_COOKIE:
        raise Refused("dhcp_not_bootp")
    out = bytearray(payload)
    for at in (12, 16, 20, 24):  # ciaddr, yiaddr, siaddr, giaddr
        out[at : at + 4] = maps.v4_of(payload[at : at + 4])
    htype, hlen = payload[1], payload[2]
    if htype == 1 and hlen == 6:
        out[28:34] = maps.mac_of(payload[28:34])
        out[34:44] = b"\0" * 10
    else:
        out[28:44] = b"\0" * 16
    for start, end in ((44, 108), (108, 236)):  # sname, file
        field = payload[start:end]
        text = field.split(b"\0", 1)[0]
        out[start:end] = scrub_text(text, maps) + b"\0" * (end - start - len(text))
    pos = DHCP_OPTIONS
    while pos < len(payload):
        code = payload[pos]
        if code == 0:
            pos += 1
            continue
        if code == 255:
            out[pos + 1 :] = b"\0" * (len(payload) - pos - 1)
            break
        if pos + 2 > len(payload) or pos + 2 + payload[pos + 1] > len(payload):
            raise Refused("dhcp_option_truncated")
        n = payload[pos + 1]
        out[pos + 2 : pos + 2 + n] = scrub_dhcp_option(code, payload[pos + 2 : pos + 2 + n], maps)
        pos += 2 + n
    return bytes(out)


def scrub_wsd(payload, maps):
    """WS-Discovery (SOAP over UDP): the markup is kept, the text of every
    element and the value of every attribute are scrubbed, except namespace
    declarations and the standard URIs of the protocol's own vocabulary."""
    body = payload.lstrip(b"\xef\xbb\xbf \t\r\n")
    if not body.startswith(b"<"):
        raise Refused("wsd_not_xml")
    out = bytearray(payload)
    pos = len(payload) - len(body)
    while pos < len(payload):
        if payload[pos] != 0x3C:  # text up to the next tag
            end = payload.find(b"<", pos)
            end = len(payload) if end < 0 else end
            text = payload[pos:end]
            if text.strip() and not text.strip().startswith(WSD_KEEP_URIS):
                out[pos:end] = scrub_text(text, maps)
            pos = end
            continue
        if payload.startswith(b"<!--", pos):
            end = payload.find(b"-->", pos)
            if end < 0:
                raise Refused("wsd_comment_open")
            out[pos + 4 : end] = scrub_text(payload[pos + 4 : end], maps)
            pos = end + 3
            continue
        if payload.startswith(b"<![CDATA[", pos) or payload.startswith(b"<!", pos):
            raise Refused("wsd_markup_declaration")
        end = payload.find(b">", pos)
        if end < 0:
            raise Refused("wsd_tag_open")
        if not payload.startswith(b"<?xml", pos):
            scrub_wsd_attributes(payload, pos, end, maps, out)
        pos = end + 1
    return bytes(out)


def scrub_wsd_attributes(payload, start, end, maps, out):
    """Scrub the quoted attribute values of the tag at payload[start:end]."""
    pos = start
    while True:
        eq = payload.find(b"=", pos, end)
        if eq < 0:
            return
        quote = payload[eq + 1 : eq + 2]
        if quote not in (b'"', b"'"):
            raise Refused("wsd_attribute_unquoted")
        close = payload.find(quote, eq + 2, end)
        if close < 0:
            raise Refused("wsd_attribute_open")
        name = payload[pos:eq].split()[-1] if payload[pos:eq].split() else b""
        value = payload[eq + 2 : close]
        if not (name == b"xmlns" or name.startswith(b"xmlns:") or value.startswith(WSD_KEEP_URIS)):
            out[eq + 2 : close] = scrub_text(value, maps)
        pos = close + 1


def scrub_udp_payload(flow, sport, dport, payload, maps, scope):
    ports = {sport, dport}
    if ports & DNS_PORTS:
        return scrub_dns(payload, maps)
    if SSDP_PORT in ports:
        return scrub_ssdp(payload, maps)
    if NTP_PORT in ports:
        return scrub_ntp(payload, maps)
    if ports & DHCP_PORTS:
        return scrub_dhcp(payload, maps)
    if WSD_PORT in ports:
        return scrub_wsd(payload, maps)
    if scope == "own":
        quic = maps.quic.rewrite(flow, payload)
        return quic if quic is not None else own_payload(payload, maps)
    raise Refused("udp_port_%d_%d" % (min(ports), max(ports)))


def own_payload(payload, maps):
    """The capturer's own payload, as sent, except for the addresses in it.

    A protocol can carry its endpoints' addresses in its payload (an RTPS
    participant announces its locators), and those are the addresses the
    headers carried. Every MAC and IP address the file's headers carry is
    replaced wherever its bytes stand, by its mapping, which has its length.
    """
    out = payload
    for table in (maps.v6, maps.v4, maps.mac):
        for original, mapped in table.items():
            if original in out:
                out = out.replace(original, mapped)
    return out


def prescan(frame, maps, scope):
    """Map the addresses of one frame's headers, so a payload read before the
    frame that first carries an address still has its mapping, and, in the
    capturer's own traffic, read the QUIC Initials the frame carries."""
    maps.mac_of(bytes(frame[0:6]))
    maps.mac_of(bytes(frame[6:12]))
    ethertype = struct.unpack("!H", frame[12:14])[0]
    if ethertype == ETH_IPV4:
        maps.v4_of(bytes(frame[26:30]))
        maps.v4_of(bytes(frame[30:34]))
    elif ethertype == ETH_IPV6:
        maps.v6_of(bytes(frame[22:38]))
        maps.v6_of(bytes(frame[38:54]))
    udp = udp_of(frame)
    if scope == "own" and udp is not None:
        src, sport, dst, dport, payload = udp
        maps.quic.observe(udp_flow(maps_addr(maps, src), sport, maps_addr(maps, dst), dport), payload)


def udp_of(frame):
    """(source, source port, destination, destination port, payload) of a UDP
    datagram in an unfragmented IPv4 packet with no options or an IPv6 packet
    with no extension header; None for any other frame."""
    if len(frame) < 14:
        return None
    ethertype = struct.unpack("!H", frame[12:14])[0]
    ip = 14
    if ethertype == ETH_IPV4 and len(frame) >= ip + 28:
        if frame[ip] != 0x45 or frame[ip + 9] != PROTO_UDP:
            return None
        if struct.unpack("!H", frame[ip + 6 : ip + 8])[0] & 0x3FFF:
            return None
        src, dst, udp = bytes(frame[ip + 12 : ip + 16]), bytes(frame[ip + 16 : ip + 20]), ip + 20
    elif ethertype == ETH_IPV6 and len(frame) >= ip + 48:
        if frame[ip + 6] != PROTO_UDP:
            return None
        src, dst, udp = bytes(frame[ip + 8 : ip + 24]), bytes(frame[ip + 24 : ip + 40]), ip + 40
    else:
        return None
    sport, dport, length = struct.unpack("!3H", frame[udp : udp + 6])
    if length < 8 or udp + length > len(frame):
        return None
    return src, sport, dst, dport, bytes(frame[udp + 8 : udp + length])


def maps_addr(maps, raw):
    return maps.v4_of(raw) if len(raw) == 4 else maps.v6_of(raw)


def udp_flow(src, sport, dst, dport):
    """One UDP flow, either way, by its endpoints' mapped addresses."""
    return frozenset(((src, sport), (dst, dport)))


def transport_checksum(src, dst, proto, segment, v6):
    if v6:
        pseudo = src + dst + struct.pack("!I3xB", len(segment), proto)
    else:
        pseudo = src + dst + struct.pack("!BBH", 0, proto, len(segment))
    return checksum16(pseudo + segment)


def rewrite_transport(proto, src, dst, segment, maps, scope, v6):
    seg = bytearray(segment)
    if proto == PROTO_UDP:
        if len(seg) < 8:
            raise Refused("udp_short")
        sport, dport, length, old = struct.unpack("!4H", seg[:8])
        body = bytes(seg[8:length]) if length <= len(seg) else None
        if body is None:
            raise Refused("udp_truncated")
        body = scrub_udp_payload(udp_flow(src, sport, dst, dport), sport, dport, body, maps, scope)
        seg = bytearray(seg[:8] + body + seg[length:])
        seg[6:8] = b"\0\0"
        if old != 0 or v6:
            ck = transport_checksum(src, dst, proto, bytes(seg), v6) or 0xFFFF
            seg[6:8] = struct.pack("!H", ck)
        return bytes(seg)
    if proto == PROTO_TCP and scope == "own":
        if len(seg) >= 20:
            offset = (seg[12] >> 4) * 4
            seg[offset:] = own_payload(bytes(seg[offset:]), maps)
            seg[16:18] = b"\0\0"
            seg[16:18] = struct.pack("!H", transport_checksum(src, dst, proto, bytes(seg), v6))
        return bytes(seg)
    raise Refused("ip_proto_%d" % proto)


def rewrite_frame(frame, maps, scope):
    if len(frame) < 14:
        raise Refused("ethernet_short")
    out = bytearray(frame)
    out[0:6] = maps.mac_of(bytes(frame[0:6]))
    out[6:12] = maps.mac_of(bytes(frame[6:12]))
    ethertype = struct.unpack("!H", frame[12:14])[0]
    ip = 14
    if ethertype == ETH_IPV4:
        ihl = (frame[ip] & 0x0F) * 4
        total = struct.unpack("!H", frame[ip + 2 : ip + 4])[0]
        proto = frame[ip + 9]
        frag = struct.unpack("!H", frame[ip + 6 : ip + 8])[0]
        if frag & 0x3FFF:
            raise Refused("ipv4_fragment")
        src = maps.v4_of(bytes(frame[ip + 12 : ip + 16]))
        dst = maps.v4_of(bytes(frame[ip + 16 : ip + 20]))
        out[ip + 12 : ip + 16] = src
        out[ip + 16 : ip + 20] = dst
        if ihl > 20:
            raise Refused("ipv4_options")
        seg = rewrite_transport(proto, src, dst, frame[ip + ihl : ip + total], maps, scope, False)
        out[ip + ihl : ip + total] = seg
        out[ip + 10 : ip + 12] = b"\0\0"
        out[ip + 10 : ip + 12] = struct.pack("!H", checksum16(bytes(out[ip : ip + ihl])))
        return bytes(out)
    if ethertype == ETH_IPV6:
        plen = struct.unpack("!H", frame[ip + 4 : ip + 6])[0]
        nxt = frame[ip + 6]
        src = maps.v6_of(bytes(frame[ip + 8 : ip + 24]))
        dst = maps.v6_of(bytes(frame[ip + 24 : ip + 40]))
        out[ip + 8 : ip + 24] = src
        out[ip + 24 : ip + 40] = dst
        seg = rewrite_transport(nxt, src, dst, frame[ip + 40 : ip + 40 + plen], maps, scope, True)
        out[ip + 40 : ip + 40 + plen] = seg
        return bytes(out)
    raise Refused("ethertype_%04x" % ethertype)


def read_pcap(data):
    if len(data) < 24:
        raise SystemExit("not a pcap: too short")
    magic = data[:4]
    if magic == b"\xd4\xc3\xb2\xa1":
        endian, nano = "<", False
    elif magic == b"\xa1\xb2\xc3\xd4":
        endian, nano = ">", False
    elif magic == b"\x4d\x3c\xb2\xa1":
        endian, nano = "<", True
    elif magic == b"\xa1\xb2\x3c\x4d":
        endian, nano = ">", True
    else:
        raise SystemExit("not a classic pcap (pcapng is not read): magic %s" % magic.hex())
    linktype = struct.unpack(endian + "I", data[20:24])[0]
    if linktype != LINKTYPE_ETHERNET:
        raise SystemExit("link type %d is not Ethernet" % linktype)
    pos = 24
    records = []
    while pos + 16 <= len(data):
        sec, frac, incl, orig = struct.unpack(endian + "4I", data[pos : pos + 16])
        frame = data[pos + 16 : pos + 16 + incl]
        if len(frame) != incl:
            break
        if incl != orig:
            raise SystemExit("record at %d is truncated by the snap length" % pos)
        records.append((sec, frac, frame))
        pos += 16 + incl
    return records, nano


def write_pcap(records, nano):
    magic = b"\x4d\x3c\xb2\xa1" if nano else b"\xd4\xc3\xb2\xa1"
    head = magic + struct.pack("<HHiIII", 2, 4, 0, 0, 262144, LINKTYPE_ETHERNET)
    body = b"".join(
        struct.pack("<4I", sec, frac, len(frame), len(frame)) + frame
        for sec, frac, frame in records
    )
    return head + body


def anonymise(data, scope):
    records, nano = read_pcap(data)
    maps = Maps()
    kept, dropped = [], {}
    base = records[0][0] if records else 0
    # A file already rebased (its clock inside the rebased window) keeps its
    # clock, so a file cut out of an anonymised capture is still a fixed point.
    if REBASE_EPOCH <= base < REBASE_EPOCH + REBASE_WINDOW:
        base = REBASE_EPOCH
    for _, _, frame in records:
        try:
            prescan(frame, maps, scope)
        except (Refused, IndexError, struct.error):
            pass  # the main pass counts this frame under its reason
    maps.quic.plan(maps)
    for sec, frac, frame in records:
        try:
            out = rewrite_frame(frame, maps, scope)
        except (Refused, IndexError, struct.error) as why:
            reason = str(why) if isinstance(why, Refused) else "malformed"
            dropped[reason] = dropped.get(reason, 0) + 1
            continue
        kept.append((REBASE_EPOCH + sec - base, frac, out))
    report = {
        "packets_in": len(records),
        "packets_kept": len(kept),
        "dropped": dict(sorted(dropped.items())),
        "macs_mapped": len(maps.mac),
        "ipv4_mapped": len(maps.v4),
        "ipv6_mapped": len(maps.v6),
        "labels_replaced": len(maps.labels),
    }
    if maps.quic.flows:
        report["quic_initials"] = maps.quic.initials
        report["quic_server_names"] = maps.quic.names
    return write_pcap(kept, nano), maps, report


def quic_plaintexts(data):
    """The plaintexts of every QUIC Initial a capture holds, which anyone can
    open, so the leak check reads what the file's bytes hide."""
    reader = quic_initial.Reader()
    out = []
    for _, _, frame in read_pcap(data)[0]:
        udp = udp_of(frame)
        if udp is not None:
            out.extend(i.plaintext for i in reader.datagram(udp[4]))
    return b"".join(out)


def leaks(output, maps, forbid):
    found = []
    output = output + quic_plaintexts(output)
    lowered = output.lower()
    for value in sorted(maps.originals):
        if len(value) < LEAK_MIN:
            continue
        if value in output or value.lower() in lowered:
            found.append(value)
    for word in forbid:
        if word.lower().encode() in lowered:
            found.append(word.encode())
    return found


def read_manifest(path):
    """`corpus.json5`, which this tool writes in a JSON5 subset: `//` comments,
    unquoted keys and trailing commas, and nothing else JSON lacks."""
    import re

    with open(path) as f:
        text = f.read()
    text = "\n".join(line for line in text.splitlines() if not line.lstrip().startswith("//"))
    text = re.sub(r"(?m)^(\s*)([A-Za-z_][A-Za-z0-9_]*):", r'\1"\2":', text)
    text = re.sub(r",(\s*[}\]])", r"\1", text)
    return json.loads(text)


def verify_corpus(directory):
    """Every corpus file is a fixed point of the tool: anonymising it again
    changes no byte, so it holds no address, name or value the tool would
    replace. A raw capture committed by mistake fails here."""
    manifest = read_manifest(os.path.join(directory, "corpus.json5"))
    failures = []
    for entry in manifest["files"]:
        with open(os.path.join(directory, entry["file"]), "rb") as f:
            data = f.read()
        output, _maps, report = anonymise(data, entry["scope"])
        if output != data:
            failures.append(
                "%s: anonymising it again changes it (%s)" % (entry["file"], json.dumps(report, sort_keys=True))
            )
    listed = {e["file"] for e in manifest["files"]}
    for name in sorted(os.listdir(directory)):
        if name.endswith(".pcap") and name not in listed:
            failures.append("%s: a capture the manifest does not list" % name)
    if failures:
        print("capture-anonymise verify FAIL:")
        for f in failures:
            print("  " + f)
        return 1
    print("capture-anonymise verify OK: %d corpus file(s) are fixed points" % len(listed))
    return 0


def run(args):
    with open(args.input, "rb") as f:
        data = f.read()
    output, maps, report = anonymise(data, args.scope)
    found = leaks(output, maps, args.forbid)
    report["leaks"] = len(found)
    if found:
        print("capture-anonymise FAIL: %d original value(s) survive in the output" % len(found))
        for value in found[:20]:
            print("  %r" % value)
        return 1
    with open(args.output, "wb") as f:
        f.write(output)
    if args.report:
        with open(args.report, "w") as f:
            json.dump(report, f, indent=1, sort_keys=True)
            f.write("\n")
    print("capture-anonymise OK: " + json.dumps(report, sort_keys=True))
    return 0


# ── selftest ──────────────────────────────────────────────────────────────────


def _udp4(src, dst, sport, dport, body, src_mac=b"\x10\x22\x33\x44\x55\x66"):
    udp = struct.pack("!4H", sport, dport, 8 + len(body), 0) + body
    ck = transport_checksum(src, dst, PROTO_UDP, udp, False) or 0xFFFF
    udp = udp[:6] + struct.pack("!H", ck) + udp[8:]
    ip = bytearray(struct.pack("!BBHHHBBH", 0x45, 0, 20 + len(udp), 1, 0, 64, PROTO_UDP, 0) + src + dst)
    ip[10:12] = struct.pack("!H", checksum16(bytes(ip)))
    eth = b"\x01\x00\x5e\x00\x00\xfb" + src_mac + struct.pack("!H", ETH_IPV4)
    return eth + bytes(ip) + udp


def _dns_name(name):
    return b"".join(bytes([len(p)]) + p for p in name.split(b".")) + b"\0"


def _quic_client(stream_frames):
    """A version 1 client Initial of the RFC 9001 sample connection whose
    payload is `stream_frames`, padded."""
    q = quic_initial
    header, _, _ = q.SAMPLES[q.VERSION_1]
    keys = q.Keys(q.VERSION_1, q.SAMPLE_ODCID, q.CLIENT)
    return q.seal(keys, header, 4, 2, stream_frames.ljust(1162, b"\0"))


def _dhcp_request(mac, options):
    header = struct.pack("!BBBBIHH", 1, 1, 6, 0, 0x3903F326, 0, 0x8000)
    header += b"\0" * 16 + mac + b"\0" * 10 + b"\0" * 192
    return header + DHCP_COOKIE + options + b"\xff" + b"\0" * 7


def _selftest_dhcp(check, host):
    mac = b"\x10\x22\x33\x44\x55\x66"
    options = (
        b"\x35\x01\x03"  # message type: request
        + b"\x3d\x07\x01" + mac  # client id: the MAC
        + b"\x32\x04" + host  # requested address
        + b"\x0c\x0bCoinsLaptop"  # host name
        + b"\x51\x12\x00\x00\x00CoinsLaptop.lan"  # FQDN, as text
        + b"\x3c\x08MSFT 5.0"  # vendor class
        + b"\x2b\x04\xde\xad\xbe\xef"  # vendor-specific
        + b"\x37\x03\x01\x03\x06"  # parameter request list
    )
    raw_payload = _dhcp_request(mac, options)
    frame = _udp4(b"\0\0\0\0", b"\xff\xff\xff\xff", 68, 67, raw_payload, src_mac=mac)
    raw = write_pcap([(1700000000, 0, frame)], False)
    out, maps, report = anonymise(raw, "lan")
    check(report["packets_kept"] == 1, "a DHCP request is read: %r" % report)
    check(not leaks(out, maps, ["coins", "msft"]), "no DHCP identity survives: %r" % leaks(out, maps, ["coins"]))
    check(mac not in out and host not in out, "the client's MAC and requested address are gone")
    check(b"\xde\xad\xbe\xef" not in out, "a vendor-specific option is zeroed")
    check(b"\x35\x01\x03" in out and b"\x37\x03\x01\x03\x06" in out, "message type and request list are kept")
    check(b".lan" in out, "the FQDN keeps its top-level label")
    check(len(out) == len(raw), "the DHCP datagram keeps its length")
    check(anonymise(out, "lan")[0] == out, "a DHCP capture is a fixed point")
    short = write_pcap([(1700000000, 0, _udp4(host, b"\xff\xff\xff\xff", 68, 67, b"\x01" * 100))], False)
    check(anonymise(short, "lan")[2]["dropped"] == {"dhcp_not_bootp": 1}, "a datagram that is not BOOTP is dropped")


def _selftest_wsd(check, host):
    hello = (
        b'<?xml version="1.0" encoding="utf-8"?>'
        b'<soap:Envelope xmlns:soap="http://www.w3.org/2003/05/soap-envelope"'
        b' xmlns:wsa="http://schemas.xmlsoap.org/ws/2004/08/addressing"'
        b' xmlns:wsd="http://schemas.xmlsoap.org/ws/2005/04/discovery">'
        b"<soap:Header><wsa:To>urn:schemas-xmlsoap-org:ws:2005:04:discovery</wsa:To>"
        b"<wsa:Action>http://schemas.xmlsoap.org/ws/2005/04/discovery/Hello</wsa:Action>"
        b"<wsa:MessageID>urn:uuid:9b1c4e52-7f3a-4c11-8d2e-0a1b2c3d4e5f</wsa:MessageID>"
        b'<wsd:AppSequence InstanceId="1761530000" MessageNumber="3"/></soap:Header>'
        b"<soap:Body><wsd:Hello><wsa:EndpointReference><wsa:Address>"
        b"urn:uuid:6a5b4c3d-2e1f-4a0b-9c8d-7e6f5a4b3c2d</wsa:Address></wsa:EndpointReference>"
        b"<wsd:Types>wsdp:Device pub:Computer</wsd:Types>"
        b"<wsd:Scopes>onvif://www.onvif.org/name/OfficeCam</wsd:Scopes>"
        b"<wsd:XAddrs>http://192.168.130.7:5357/6a5b4c3d</wsd:XAddrs>"
        b"</wsd:Hello></soap:Body></soap:Envelope>"
    )
    raw = write_pcap([(1700000000, 0, _udp4(host, b"\xef\xff\xff\xfa", 3702, 3702, hello))], False)
    out, maps, report = anonymise(raw, "lan")
    check(report["packets_kept"] == 1, "a WS-Discovery Hello is read: %r" % report)
    check(not leaks(out, maps, ["officecam"]), "no WS-Discovery identity survives")
    check(b"9b1c4e52" not in out and b"6a5b4c3d" not in out, "the message and endpoint UUIDs are gone")
    check(b"192.168.130.7" not in out, "the address in XAddrs is gone")
    check(b"discovery/Hello</wsa:Action>" in out, "the action is kept")
    check(b'xmlns:wsd="http://schemas.xmlsoap.org/ws/2005/04/discovery"' in out, "namespace declarations are kept")
    check(b"<wsd:XAddrs>" in out and b"</soap:Envelope>" in out, "the markup is kept")
    check(len(out) == len(raw), "the WS-Discovery datagram keeps its length")
    check(anonymise(out, "lan")[0] == out, "a WS-Discovery capture is a fixed point")
    junk = write_pcap([(1700000000, 0, _udp4(host, b"\xef\xff\xff\xfa", 3702, 3702, b"binary"))], False)
    check(anonymise(junk, "lan")[2]["dropped"] == {"wsd_not_xml": 1}, "a datagram that is not XML is dropped")


def _selftest_quic(check, client, server):
    q = quic_initial
    q.selftest(check)
    # The RFC's connection between two containers: the client's Initial names
    # example.com, the server answers.
    raw = write_pcap(
        [
            (1700000000, 0, _udp4(client, server, 50000, 443, q.sample_client_packet(q.VERSION_1))),
            (1700000001, 0, _udp4(server, client, 443, 50000, q.SAMPLES[q.VERSION_1][2])),
        ],
        False,
    )
    out, maps, report = anonymise(raw, "own")
    hidden = quic_plaintexts(out)
    check(report.get("quic_initials") == 2 and report.get("quic_server_names") == 1, "both Initials are read: %r" % report)
    check(b"example" in quic_plaintexts(raw) and b"example" not in hidden, "the server name is replaced inside the Initial")
    check(b".com" in hidden, "its top-level domain is kept")
    check(len(hidden) == len(quic_plaintexts(raw)), "the Initials still open, at their lengths")
    check(not leaks(out, maps, ["example"]), "the leak check reads the Initials it can open")
    check(q.SAMPLES[q.VERSION_1][2] in out, "the server's Initial, which names nothing, is kept as it was")
    check(anonymise(out, "own")[0] == out, "a QUIC capture is a fixed point")
    # A single-label server name names the host.
    stream = q.SAMPLE_CLIENT_CRYPTO[4:]
    single = q.SAMPLE_CLIENT_CRYPTO[:4] + stream.replace(b"example.com", b"quicserverx")
    raw = write_pcap([(1700000000, 0, _udp4(client, server, 50000, 443, _quic_client(single)))], False)
    out, _, _ = anonymise(raw, "own")
    check(b"quicserverx" not in quic_plaintexts(out), "a single-label server name is replaced")
    # A ClientHello the capture holds only the start of is not read as
    # whole: its Initial is dropped.
    part = b"\x06\x00\x40\x64" + stream[:100]
    raw = write_pcap([(1700000000, 0, _udp4(client, server, 50000, 443, _quic_client(part)))], False)
    _, _, report = anonymise(raw, "own")
    check(report["dropped"] == {"quic_client_hello_incomplete": 1}, "a partial ClientHello is dropped: %r" % report)


def selftest():
    failures = []
    checks = []

    def check(cond, what):
        checks.append(what)
        if not cond:
            failures.append(what)

    host = b"\xc0\xa8\x82\x07"  # 192.168.130.7
    mdns = (
        struct.pack("!6H", 0, 0x8400, 0, 2, 0, 0)
        + _dns_name(b"Coins-Laptop.local")
        + struct.pack("!HHIH", 1, 0x8001, 120, 4)
        + host
        + b"\xc0\x0c"  # a second record whose name points at the first
        + struct.pack("!HHIH", 16, 1, 120, 14)
        + b"\x0dmodel=XPS9310"
    )
    ssdp = (
        b"NOTIFY * HTTP/1.1\r\nHOST: 239.255.255.250:1900\r\n"
        b"NT: upnp:rootdevice\r\nUSN: uuid:1234abcd-0000-1111-2222-333344445555::upnp:rootdevice\r\n"
        b"SERVER: Linux/5.4 UPnP/1.0 FancyTV/2.1\r\n"
        b"LOCATION: http://192.168.130.7:49152/desc.xml\r\n\r\n"
    )
    frames = [
        _udp4(host, b"\xe0\x00\x00\xfb", 5353, 5353, mdns),
        _udp4(host, b"\xef\xff\xff\xfa", 1900, 1900, ssdp),
        _udp4(host, b"\xe0\x00\x00\xfb", 9999, 9999, b"unknown protocol"),
    ]
    records = [(1700000000 + i, 0, f) for i, f in enumerate(frames)]
    raw = write_pcap(records, False)
    out, maps, report = anonymise(raw, "lan")
    check(report["packets_kept"] == 2, "the unknown protocol is dropped: %r" % report)
    check(report["dropped"] == {"udp_port_9999_9999": 1}, "the drop is counted: %r" % report)
    check(not leaks(out, maps, ["coins"]), "no original value survives: %r" % leaks(out, maps, ["coins"]))
    check(b"Coins-Laptop" not in out and b"XPS9310" not in out, "the host and TXT value are gone")
    check(b"192.168.130.7" not in out and host not in out, "the address is gone, as text and bytes")
    check(b"FancyTV" not in out and b"1234abcd" not in out, "the SSDP identities are gone")
    check(b"local" in out and b"upnp:rootdevice" in out, "the protocol vocabulary is kept")
    check(len(out) == len(raw) - (16 + len(frames[2])), "every kept record keeps its length")
    kept, _ = read_pcap(out)
    for (_, _, a), (_, _, b) in zip(kept, records):
        check(len(a) == len(b), "a record changed length")
    # The checksums of the rewritten packets verify.
    for _, _, f in kept:
        ip = f[14:34]
        check(checksum16(ip) == 0, "the IPv4 header checksum verifies")
        udp = f[34:]
        check(transport_checksum(ip[12:16], ip[16:20], PROTO_UDP, udp, False) in (0, 0xFFFF), "the UDP checksum verifies")
    # Timestamps are rebased and keep their spacing.
    check([r[0] for r in kept] == [REBASE_EPOCH, REBASE_EPOCH + 1], "timestamps are rebased")
    # A leak is refused: a forbidden word still present is reported.
    check(leaks(out, maps, ["upnp"]) == [b"upnp"], "a forbidden word is found")
    # An anonymised file is a fixed point: a second pass changes no byte, and
    # a raw one is not.
    again, _, _ = anonymise(out, "lan")
    check(again == out, "anonymising twice changes nothing")
    check(anonymise(raw, "lan")[0] != raw, "a raw capture is not a fixed point")
    # The capturer's own traffic keeps its payload, except for the addresses
    # in it: a locator announcing the sender's own address carries the mapped
    # one, at the same offset.
    peer = b"\xac\x12\x00\x03"  # 172.18.0.3
    own_raw = write_pcap(
        [(1700000000, 0, _udp4(host, peer, 7400, 7410, b"RTPS" + host + b"tail"))], False
    )
    own_out, own_maps, _ = anonymise(own_raw, "own")
    check(not leaks(own_out, own_maps, []), "an own payload holds no original address")
    check(b"RTPS" + own_maps.v4[host] + b"tail" in own_out, "the locator carries the mapped address")
    check(anonymise(own_out, "own")[0] == own_out, "an own capture is a fixed point too")
    # LLMNR asks for a single-label name, which names the host.
    llmnr = struct.pack("!6H", 7, 0, 1, 0, 0, 0) + _dns_name(b"printer") + struct.pack("!HH", 1, 1)
    l_out, _, _ = anonymise(write_pcap([(1700000000, 0, _udp4(host, b"\xe0\x00\x00\xfc", 5355, 5355, llmnr))], False), "lan")
    check(b"printer" not in l_out, "a single-label DNS name is replaced, not kept as a top-level domain")
    _selftest_dhcp(check, host)
    _selftest_wsd(check, host)
    _selftest_quic(check, host, peer)
    if failures:
        print("capture-anonymise selftest FAIL:")
        for f in failures:
            print("  " + f)
        return 1
    print("capture-anonymise selftest: OK (%d checks)" % len(checks))
    return 0


def main():
    parser = argparse.ArgumentParser(description=__doc__.split("\n\n")[0])
    parser.add_argument("--in", dest="input")
    parser.add_argument("--out", dest="output")
    parser.add_argument("--scope", choices=("lan", "own"))
    parser.add_argument("--forbid", action="append", default=[])
    parser.add_argument("--report")
    parser.add_argument("--selftest", action="store_true")
    parser.add_argument("--verify-corpus", metavar="DIR")
    args = parser.parse_args()
    if args.selftest:
        return selftest()
    if args.verify_corpus:
        return verify_corpus(args.verify_corpus)
    if not (args.input and args.output and args.scope):
        parser.error("--in, --out and --scope are required")
    return run(args)


if __name__ == "__main__":
    import tool_memory

    tool_memory.hold(__file__)
    sys.exit(main())

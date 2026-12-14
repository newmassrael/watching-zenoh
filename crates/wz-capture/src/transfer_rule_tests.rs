// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The declaration lines a described transfer is read by: a transfer protocol, a key table and the
//! keys bound to a protocol's channels.

use alloc::format;
use alloc::string::{String, ToString};
use alloc::vec::Vec;

use crate::payload::formats::{DeclarationKind, FormatMap, FormatMapError};
use crate::transfer_protocol::To;

/// A protocol of two channels whose target is read by the table `keys-a`, on one line.
pub(crate) const PROTOCOL: &str = concat!(
    r#"{"name":"handover-a","transfer":{"#,
    r#""layouts":{"#,
    r#""control":{"protobuf":[{"name":"id","number":2,"wire":"fixed64"},{"name":"by","number":3},"#,
    r#"{"name":"bytes","number":6},{"name":"word","number":7},{"name":"about","number":9},"#,
    r#"{"name":"kind","number":11}]},"#,
    r#""chunk":{"record":[{"name":"id","bytes":8},{"name":"at","bytes":2},"#,
    r#"{"name":"bits","bytes":1,"split":[{"name":"end","lsb":7,"width":1}]},"#,
    r#"{"name":"len","bytes":1}]}},"#,
    r#""channels":{"#,
    r#""open":{"layout":"control","classes":{"#,
    r#""offer":{"when":{"kind":8},"roles":{"id":"id","sender":"by","target":"about","total":"bytes"}},"#,
    r#""answer":{"when":{"kind":9},"roles":{"id":"id","receiver":"by","result":"word"}}}},"#,
    r#""stop":{"layout":"control","classes":{"#,
    r#""end":{"when":{"kind":5},"roles":{"id":"id","moved":"bytes"}},"#,
    r#""abort":{"when":{"kind":7},"roles":{"id":"id","reason":"word"}}}},"#,
    r#""pieces":{"layout":"chunk","to":"node","classes":{"#,
    r#""piece":{"roles":{"id":"id","index":"at","last":"bits.end","chunk_bytes":"len"}}}}},"#,
    r#""pieces":{"size":"first","order":"strict"},"#,
    r#""results":{"accepted":20,"busy":30},"reasons":{"late":4},"#,
    r#""target":{"keys":"keys-a"},"total_max":65536}}"#
);

/// The key table its targets are read by.
pub(crate) const KEYS: &str = r#"{"name":"keys-a","keys":{"257":"demo/pose","258":"demo/map"}}"#;

/// The definitions, and a rule for each channel.
pub(crate) fn declarations() -> String {
    format!(
        "#handover-a={PROTOCOL}\n#keys-a={KEYS}\ndemo/ctl/open=handover-a@open\n\
         demo/ctl/stop=handover-a@stop\ndemo/ctl/part=handover-a@pieces"
    )
}

fn refused(text: &str) -> (usize, String) {
    let error = FormatMap::new().declare_all(text).expect_err(text);
    (error.line, error.error.to_string())
}

#[test]
fn a_transfer_is_declared_and_reads_back_as_it_was_written() {
    let text = declarations();
    let mut map = FormatMap::new();
    let read = map.declare_all_described(&text).expect("declared");
    let kinds: Vec<_> = read
        .iter()
        .map(|(_, line)| (line.kind, line.pattern.as_deref(), line.rule_index))
        .collect();
    assert_eq!(
        kinds,
        [
            (DeclarationKind::TransferProtocol, None, None),
            (DeclarationKind::KeyTable, None, None),
            (
                DeclarationKind::TransferChannel,
                Some("demo/ctl/open"),
                Some(0)
            ),
            (
                DeclarationKind::TransferChannel,
                Some("demo/ctl/stop"),
                Some(1)
            ),
            (
                DeclarationKind::TransferChannel,
                Some("demo/ctl/part"),
                Some(2)
            ),
        ]
    );
    let lines: Vec<String> = map.declarations().into_iter().map(|d| d.text).collect();
    assert_eq!(lines.join("\n"), text);
    assert_eq!(map.keying_text(), text);
    assert!(!map.is_empty());
    assert!(map.has_transfer_rules());

    let found = map.transfer_for("demo/ctl/part").expect("a channel");
    assert_eq!(found.rule.index, 2);
    let binding = found.binding;
    let channel = &binding.protocol.channels()[binding.channel];
    let name = binding.protocol.channel_name(binding.channel);
    assert_eq!((name, channel.to()), ("pieces", To::Node));
    let keys = binding.keys.as_ref().expect("a key table");
    assert_eq!(keys.key(258), Some("demo/map"));
    let used = map.transfer_definitions_of(found.id);
    let named: Vec<_> = map
        .declarations()
        .into_iter()
        .filter(|d| used.contains(&d.id))
        .map(|d| d.kind)
        .collect();
    assert_eq!(
        named,
        [DeclarationKind::TransferProtocol, DeclarationKind::KeyTable]
    );
    assert!(map.transfer_for("demo/pose").is_none());
    assert!(
        map.matching_rule("demo/ctl/open").is_none(),
        "a channel is no format"
    );
}

/// The key's own rule still reads a message of a channel, whichever was declared first.
#[test]
fn a_channel_does_not_compete_with_the_rule_of_its_key() {
    let mut map = FormatMap::new();
    let text = format!("demo/ctl/*=protobuf\n{}", declarations());
    if map.declare_all(&text).is_err() {
        // A build whose matcher has no wildcards refuses the pattern and nothing else.
        map = FormatMap::new();
        let text = format!("demo/ctl/open=protobuf\n{}", declarations());
        map.declare_all(&text).expect("declared");
    }
    assert!(map.matching_rule("demo/ctl/open").is_some());
    assert!(map.transfer_for("demo/ctl/open").is_some());
}

#[test]
fn a_transfer_that_cannot_be_read_is_refused_at_its_line() {
    for (text, line, sentence) in [
        (
            "#handover-a={\"name\":\"handover-a\",\"transfer\":{}}".to_string(),
            0,
            "the transfer protocol described for `handover-a` is not readable: ",
        ),
        (
            "\n#keys-a={\"name\":\"keys-a\",\"keys\":{}}".to_string(),
            1,
            "the key table described for `keys-a` is not readable: ",
        ),
        (
            format!("#handover-b={PROTOCOL}"),
            0,
            "the profile is declared as `handover-b` and its description names itself \
             `handover-a`",
        ),
        (
            format!("#keys-a={KEYS}\n#keys-a={KEYS}"),
            1,
            "`keys-a` is already a format name here",
        ),
        (
            format!("#handover-a={PROTOCOL}\n#keys-a={KEYS}\ndemo/a=handover-a"),
            2,
            "the transfer channel `handover-a` is refused: a key is bound to one of the \
             protocol's channels: handover-a@open, handover-a@stop, handover-a@pieces",
        ),
        (
            format!("#handover-a={PROTOCOL}\n#keys-a={KEYS}\ndemo/a=handover-a@shut"),
            2,
            "the transfer channel `handover-a@shut` is refused: a key is bound",
        ),
        (
            format!("#keys-a={KEYS}\ndemo/a=keys-a"),
            1,
            "the transfer channel `keys-a` is refused: `keys-a` is a key table",
        ),
        (
            format!("#handover-a={PROTOCOL}\ndemo/a=handover-a@open"),
            1,
            "the transfer channel `handover-a@open` is refused: the protocol reads its targets \
             by the key table `keys-a`, and no line declares one",
        ),
        (
            format!("#handover-a={PROTOCOL}\n#keys-a={KEYS}\ndemo//a=handover-a@open"),
            2,
            "`demo//a` is not a key expression: ",
        ),
    ] {
        let (at, why) = refused(&text);
        assert_eq!(at, line, "{text}: {why}");
        assert!(why.starts_with(sentence), "{text}: {why}");
    }
}

/// A channel nothing of whose messages is fixed is told by its key alone, so it is bound to keys
/// and not to patterns; one whose layout has a mark may be.
#[cfg(feature = "filter-wildcards")]
#[test]
fn a_pattern_needs_a_mark_to_tell_a_channels_messages_by() {
    let unmarked = format!("#handover-a={PROTOCOL}\n#keys-a={KEYS}\ndemo/**=handover-a@pieces");
    let (line, why) = refused(&unmarked);
    assert_eq!(line, 2);
    assert!(why.contains("bind each key"), "{why}");
    let marked = unmarked.replace(
        r#"{"name":"len","bytes":1}"#,
        r#"{"name":"len","bytes":1},{"name":"mark","bytes":1,"equals":90}"#,
    );
    assert_ne!(marked, unmarked);
    let mut map = FormatMap::new();
    map.declare_all(&marked).expect("declared");
    assert!(map.transfer_for("demo/a/b").is_some());
}

/// A described format that already has the whole token for its name keeps it.
#[test]
fn a_described_format_keeps_a_name_that_reads_as_a_channel() {
    let mut map = FormatMap::new();
    map.declare_all(&format!(
        "#handover-a={PROTOCOL}\n#handover-a@open=a:u8\ndemo/a=handover-a@open"
    ))
    .expect("declared");
    assert!(map.transfer_for("demo/a").is_none());
    assert!(map.matching_rule("demo/a").is_some());
    assert!(matches!(
        map.declare("demo/b=handover-a@pieces"),
        Err(FormatMapError::BadTransferChannel(..))
    ));
}

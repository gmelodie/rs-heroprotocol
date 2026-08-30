use heroprotocol::decoder::Decoder;
use heroprotocol::protocol::TypeInfo::*;
use heroprotocol::protocol::{
    Protocol, TypeInfo, b, c, f, unit_tag, unit_tag_index, unit_tag_recycle,
};
use heroprotocol::value::{Key, Value};

static TYPEINFOS: &[TypeInfo] = &[
    Int(b(0, 8)),                                       // 0
    Blob(b(0, 8)),                                      // 1
    Struct(&[f("m_a", 0, 0), f("m_b", 1, 1)]),          // 2
    Bool,                                               // 3
    Array(b(0, 8), 0),                                  // 4
    Optional(0),                                        // 5
    Choice(b(0, 2), &[c(0, "m_x", 0), c(1, "m_y", 1)]), // 6
    Struct(&[f("__parent", 2, 0), f("m_c", 0, 1)]),     // 7
    Struct(&[f("__parent", 0, 0)]),                     // 8
    BitArray(b(0, 8)),                                  // 9
    Fourcc,                                             // 10
    Real32,                                             // 11
    Int(b(-5, 4)),                                      // 12
];

fn name(name: &'static str) -> Key {
    Key::Name(name)
}

#[test]
fn bit_packed_struct() {
    let data = [3, 2, b'h', b'i'];
    let value = Decoder::bit_packed(&data, TYPEINFOS).instance(2).unwrap();
    assert_eq!(
        value,
        Value::Struct(vec![
            (name("m_a"), Value::Int(3)),
            (name("m_b"), Value::Blob(b"hi".to_vec())),
        ])
    );
}

#[test]
fn bit_packed_offsets_and_bools() {
    let data = [0x0a];
    let mut decoder = Decoder::bit_packed(&data, TYPEINFOS);
    assert_eq!(decoder.instance(12).unwrap(), Value::Int(5));
    assert_eq!(decoder.instance(3).unwrap(), Value::Bool(false));
}

#[test]
fn bit_packed_array_and_optional() {
    let data = [2, 7, 9];
    assert_eq!(
        Decoder::bit_packed(&data, TYPEINFOS).instance(4).unwrap(),
        Value::Array(vec![Value::Int(7), Value::Int(9)])
    );

    assert_eq!(Decoder::bit_packed(&[0], TYPEINFOS).instance(5).unwrap(), Value::Null);
}

#[test]
fn bit_packed_choice_and_fourcc() {
    let data = [0x01, 0x00];
    assert_eq!(
        Decoder::bit_packed(&data, TYPEINFOS).instance(6).unwrap(),
        Value::Struct(vec![(name("m_y"), Value::Blob(Vec::new()))])
    );

    let data = *b"s2ma";
    assert_eq!(
        Decoder::bit_packed(&data, TYPEINFOS).instance(10).unwrap(),
        Value::Blob(b"s2ma".to_vec())
    );
}

#[test]
fn bit_packed_real32_reads_unaligned() {
    let data = [0x3f, 0x81, 0x00, 0x00, 0x00];
    let mut decoder = Decoder::bit_packed(&data, TYPEINFOS);
    assert_eq!(decoder.instance(3).unwrap(), Value::Bool(true));
    assert_eq!(decoder.instance(11).unwrap(), Value::Real(1.0));

    let aligned = [0x3f, 0x80, 0x00, 0x00];
    assert_eq!(Decoder::bit_packed(&aligned, TYPEINFOS).instance(11).unwrap(), Value::Real(1.0));
}

/// The bit count and the bits themselves, as a big-endian magnitude.
#[test]
fn bit_packed_bitarray() {
    let data = [12, 0xab, 0x0c];
    assert_eq!(
        Decoder::bit_packed(&data, TYPEINFOS).instance(9).unwrap(),
        Value::BitArray { len: 12, bits: vec![0x0a, 0xbc] }
    );
}

#[test]
fn parent_merges_into_the_child() {
    let data = [3, 2, b'h', b'i', 7];
    assert_eq!(
        Decoder::bit_packed(&data, TYPEINFOS).instance(7).unwrap(),
        Value::Struct(vec![
            (name("m_a"), Value::Int(3)),
            (name("m_b"), Value::Blob(b"hi".to_vec())),
            (name("m_c"), Value::Int(7)),
        ])
    );
}

/// A lone `__parent` that is not a struct replaces the struct.
#[test]
fn lone_parent_replaces_the_struct() {
    assert_eq!(Decoder::bit_packed(&[42], TYPEINFOS).instance(8).unwrap(), Value::Int(42));
}

#[test]
fn versioned_struct() {
    let data = [5, 4, 0, 9, 6, 2, 2, 4, b'h', b'i'];
    assert_eq!(
        Decoder::versioned(&data, TYPEINFOS).instance(2).unwrap(),
        Value::Struct(vec![
            (name("m_a"), Value::Int(3)),
            (name("m_b"), Value::Blob(b"hi".to_vec())),
        ])
    );
}

/// A field the protocol does not know is skipped whole.
#[test]
fn versioned_struct_skips_unknown_fields() {
    let data = [5, 6, 8, 2, 4, b'n', b'o', 0, 9, 6, 2, 2, 4, b'h', b'i'];
    assert_eq!(
        Decoder::versioned(&data, TYPEINFOS).instance(2).unwrap(),
        Value::Struct(vec![
            (name("m_a"), Value::Int(3)),
            (name("m_b"), Value::Blob(b"hi".to_vec())),
        ])
    );
}

#[test]
fn versioned_vint_is_zigzag_free() {
    let cases: [(&[u8], i128); 4] =
        [(&[9, 0], 0), (&[9, 0x01], 0), (&[9, 0xff, 0x02], -191), (&[9, 0xfe, 0x03], 255)];
    for (data, expected) in cases {
        assert_eq!(Decoder::versioned(data, TYPEINFOS).instance(0).unwrap(), Value::Int(expected));
    }
}

#[test]
fn versioned_choice_with_an_unknown_tag_is_empty() {
    let data = [3, 8, 9, 6];
    assert_eq!(
        Decoder::versioned(&data, TYPEINFOS).instance(6).unwrap(),
        Value::Struct(Vec::new())
    );
}

#[test]
fn truncated_input_is_an_error() {
    assert!(Decoder::bit_packed(&[3, 9, b'h'], TYPEINFOS).instance(2).is_err());
    assert!(Decoder::versioned(&[5, 4, 0, 9], TYPEINFOS).instance(2).is_err());
}

/// A corrupt length must fail rather than allocate what the buffer cannot hold.
#[test]
fn oversized_array_is_an_error() {
    assert!(Decoder::bit_packed(&[200, 1], TYPEINFOS).instance(4).is_err());
}

#[test]
fn unknown_typeid_is_an_error() {
    assert!(Decoder::bit_packed(&[0], TYPEINFOS).instance(99).is_err());
}

#[test]
fn attributes_events() {
    let mut data = vec![0x01];
    data.extend((7u32).to_le_bytes());
    data.extend((0u32).to_le_bytes());
    data.extend((7u32).to_le_bytes());
    data.extend((500u32).to_le_bytes());
    data.push(2);
    data.extend(b"\x00Hum");

    let attributes = heroprotocol::protocol::decode_replay_attributes_events(&data).unwrap();
    assert_eq!(attributes.get("source"), Some(&Value::Int(1)));
    assert_eq!(attributes.get("mapNamespace"), Some(&Value::Int(7)));

    let scopes = attributes.get("scopes").unwrap();
    let Value::Struct(scopes) = scopes else { panic!("scopes is not a map") };
    assert_eq!(scopes[0].0, Key::Int(2));
    let Value::Struct(attrids) = &scopes[0].1 else { panic!("scope is not a map") };
    assert_eq!(attrids[0].0, Key::Int(500));
    let Value::Array(values) = &attrids[0].1 else { panic!("attribute is not a list") };
    assert_eq!(values[0].get("value"), Some(&Value::Blob(b"muH".to_vec())));
}

/// Every generated table must only point at typeids it holds.
#[test]
fn generated_tables_are_consistent() {
    for &(build, protocol) in heroprotocol::versions::BUILDS {
        let count = protocol.typeinfos.len() as u32;
        let check = |typeid: u32, what: &str| {
            assert!(typeid < count, "build {build}: {what} points at typeid {typeid}");
        };
        for typeinfo in protocol.typeinfos {
            match *typeinfo {
                Array(_, typeid) | Optional(typeid) => check(typeid, "type"),
                Choice(_, choices) => choices.iter().for_each(|c| check(c.typeid, "choice")),
                Struct(fields) => fields.iter().for_each(|f| check(f.typeid, "field")),
                _ => {}
            }
        }
        for events in
            [protocol.game_event_types, protocol.message_event_types, protocol.tracker_event_types]
        {
            events.iter().for_each(|event| check(event.typeid, event.name));
        }
        check(protocol.game_eventid_typeid, "game eventid");
        check(protocol.message_eventid_typeid, "message eventid");
        check(protocol.tracker_eventid_typeid, "tracker eventid");
        check(protocol.svaruint32_typeid, "svaruint32");
        check(protocol.replay_userid_typeid, "replay userid");
        check(protocol.replay_header_typeid, "replay header");
        check(protocol.game_details_typeid, "game details");
        check(protocol.replay_initdata_typeid, "replay initdata");
    }
}

#[test]
fn builds_are_sorted_and_resolvable() {
    let builds: Vec<u32> = heroprotocol::versions::BUILDS.iter().map(|&(b, _)| b).collect();
    assert!(builds.windows(2).all(|w| w[0] < w[1]));
    assert!(heroprotocol::build(builds[0]).is_some());
    assert!(heroprotocol::build(builds[0] - 1).is_none());
    assert!(std::ptr::eq(
        heroprotocol::latest() as *const Protocol,
        heroprotocol::build(*builds.last().unwrap()).unwrap() as *const Protocol
    ));
}

#[test]
fn unit_tags_split_into_index_and_recycle() {
    let tag = unit_tag(1234, 5678);
    assert_eq!(unit_tag_index(tag), 1234);
    assert_eq!(unit_tag_recycle(tag), 5678);
}

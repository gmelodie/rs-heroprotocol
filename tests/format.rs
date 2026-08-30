use heroprotocol::pprint::pformat;
use heroprotocol::value::{Key, Value};

fn field(name: &'static str, value: Value) -> (Key, Value) {
    (Key::Name(name), value)
}

fn sample() -> Value {
    Value::Struct(vec![
        field("m_a", Value::Int(1)),
        field("m_b", Value::Blob(b"hi".to_vec())),
        field("m_c", Value::Array(vec![Value::Int(1), Value::Int(2), Value::Int(3)])),
        field("m_d", Value::Null),
        field("m_e", Value::Bool(true)),
        field("m_f", Value::Real(1.5)),
    ])
}

#[test]
fn one_line_when_it_fits() {
    assert_eq!(
        pformat(&sample(), 120),
        "{'m_a': 1, 'm_b': b'hi', 'm_c': [1, 2, 3], 'm_d': None, 'm_e': True, 'm_f': 1.5}"
    );
}

#[test]
fn one_field_per_line_when_it_does_not() {
    assert_eq!(
        pformat(&sample(), 24),
        concat!(
            "{'m_a': 1,\n",
            " 'm_b': b'hi',\n",
            " 'm_c': [1, 2, 3],\n",
            " 'm_d': None,\n",
            " 'm_e': True,\n",
            " 'm_f': 1.5}"
        )
    );
}

/// A blob wider than the line breaks into four-byte literals, as python does.
#[test]
fn long_blobs_wrap() {
    let mut blob = b"s2ma\x00\x00US".to_vec();
    blob.extend(0u8..24);
    let value = Value::Struct(vec![
        field("m_key", Value::Blob(blob)),
        field(
            "m_list",
            Value::Array(vec![
                Value::Struct(vec![field("x", Value::Int(1))]),
                Value::Struct(vec![field("y", Value::Int(2))]),
            ]),
        ),
    ]);

    assert_eq!(
        pformat(&value, 40),
        concat!(
            "{'m_key': b's2ma\\x00\\x00US'\n",
            "          b'\\x00\\x01\\x02\\x03'\n",
            "          b'\\x04\\x05\\x06\\x07'\n",
            "          b'\\x08\\t\\n\\x0b\\x0c\\r\\x0e\\x0f'\n",
            "          b'\\x10\\x11\\x12\\x13'\n",
            "          b'\\x14\\x15\\x16\\x17',\n",
            " 'm_list': [{'x': 1}, {'y': 2}]}"
        )
    );
}

/// Python sorts mixed keys by type name, so integers come before strings.
#[test]
fn integer_keys_sort_first() {
    let value = Value::Struct(vec![
        (
            Key::Int(2),
            Value::Struct(vec![(
                Key::Int(500),
                Value::Array(vec![Value::Struct(vec![field(
                    "value",
                    Value::Blob(b"muH".to_vec()),
                )])]),
            )]),
        ),
        field("z", Value::BitArray { len: 12, bits: vec![0x0a, 0xbc] }),
    ]);

    assert_eq!(pformat(&value, 20), "{2: {500: [{'value': b'muH'}]},\n 'z': (12, 2748)}");
}

#[test]
fn quotes_follow_python() {
    let value = Value::Blob(b"1-Hero-1's".to_vec());
    assert_eq!(pformat(&value, 120), "b\"1-Hero-1's\"");
}

#[test]
fn json_escapes_blobs_as_latin1() {
    let value = Value::Struct(vec![
        field("m_name", Value::Blob(b"Gr\xfcnstadt\n".to_vec())),
        field("m_bits", Value::BitArray { len: 12, bits: vec![0x0a, 0xbc] }),
        field("m_real", Value::Real(2.0)),
        field("m_none", Value::Null),
        (Key::Int(7), Value::Int(-1)),
    ]);

    assert_eq!(
        value.to_json(),
        r#"{"m_name": "Gr\u00fcnstadt\n", "m_bits": [12, 2748], "m_real": 2.0, "m_none": null, "7": -1}"#
    );
}

/// Bit arrays are wider than any integer type, so they print from their bytes.
#[test]
fn wide_bit_arrays_print_in_full() {
    let value = Value::BitArray { len: 255, bits: vec![0xff; 32] };
    let expected = "115792089237316195423570985008687907853269984665640564039457584007913129639935";
    assert_eq!(value.to_json(), format!("[255, {expected}]"));
}

/// Floats print the way python's repr does, exponent form included.
#[test]
fn floats_match_python() {
    let cases = [
        (1.0, "1.0"),
        (1.5, "1.5"),
        (-0.0, "-0.0"),
        (0.0, "0.0"),
        (100.0, "100.0"),
        (0.001, "0.001"),
        (1e-5, "1e-05"),
        (1e16, "1e+16"),
        (1234567890123456.0, "1234567890123456.0"),
        (1e15, "1000000000000000.0"),
        (1e30, "1e+30"),
        (5e-324, "5e-324"),
        (1.7976931348623157e308, "1.7976931348623157e+308"),
        (12.34567, "12.34567"),
        (-2.5e-7, "-2.5e-07"),
        (0.1, "0.1"),
    ];
    for (value, expected) in cases {
        assert_eq!(heroprotocol::value::real_repr(value), expected, "repr of {value}");
        assert_eq!(Value::Real(value).to_json(), expected, "json of {value}");
    }
}

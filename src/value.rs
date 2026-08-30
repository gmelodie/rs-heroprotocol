//! The decoded form of a protocol instance.

use std::fmt::Write as _;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Key {
    Name(&'static str),
    Int(i64),
}

/// Ordering for printing, where python sorts mixed keys by type name: int before str.
impl Ord for Key {
    fn cmp(&self, other: &Key) -> std::cmp::Ordering {
        match (self, other) {
            (Key::Int(a), Key::Int(b)) => a.cmp(b),
            (Key::Name(a), Key::Name(b)) => a.as_bytes().cmp(b.as_bytes()),
            (Key::Int(_), Key::Name(_)) => std::cmp::Ordering::Less,
            (Key::Name(_), Key::Int(_)) => std::cmp::Ordering::Greater,
        }
    }
}

impl PartialOrd for Key {
    fn partial_cmp(&self, other: &Key) -> Option<std::cmp::Ordering> {
        Some(self.cmp(other))
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum Value {
    Null,
    Bool(bool),
    Int(i128),
    Real(f64),
    /// A blob or a fourcc: raw bytes, not necessarily UTF-8.
    Blob(Vec<u8>),
    /// A name the decoder adds itself, such as `_event`.
    Str(&'static str),
    /// A bit count and those bits as a big-endian integer.
    BitArray {
        len: i64,
        bits: Vec<u8>,
    },
    Array(Vec<Value>),
    Struct(Vec<(Key, Value)>),
}

impl Value {
    pub fn struct_new() -> Value {
        Value::Struct(Vec::new())
    }

    pub fn get(&self, name: &str) -> Option<&Value> {
        let Value::Struct(fields) = self else {
            return None;
        };
        fields.iter().find(|(k, _)| matches!(k, Key::Name(n) if *n == name)).map(|(_, v)| v)
    }

    pub fn as_i64(&self) -> Option<i64> {
        match self {
            Value::Int(v) => i64::try_from(*v).ok(),
            _ => None,
        }
    }

    pub fn as_bytes(&self) -> Option<&[u8]> {
        match self {
            Value::Blob(v) => Some(v),
            Value::Str(s) => Some(s.as_bytes()),
            _ => None,
        }
    }

    pub fn fields_mut(&mut self) -> Option<&mut Vec<(Key, Value)>> {
        match self {
            Value::Struct(fields) => Some(fields),
            _ => None,
        }
    }

    /// Insert or replace a field, keeping python's dict ordering. False if this is no struct.
    #[must_use]
    pub fn insert(&mut self, key: Key, value: Value) -> bool {
        let Some(fields) = self.fields_mut() else {
            return false;
        };
        match fields.iter_mut().find(|(k, _)| *k == key) {
            Some(slot) => slot.1 = value,
            None => fields.push((key, value)),
        }
        true
    }

    #[must_use]
    pub fn insert_name(&mut self, name: &'static str, value: Value) -> bool {
        self.insert(Key::Name(name), value)
    }

    pub fn to_json(&self) -> String {
        let mut out = String::new();
        self.write_json(&mut out);
        out
    }

    fn write_json(&self, out: &mut String) {
        match self {
            Value::Null => out.push_str("null"),
            Value::Bool(b) => out.push_str(if *b { "true" } else { "false" }),
            Value::Int(v) => {
                let _ = write!(out, "{v}");
            }
            Value::Real(v) => out.push_str(&json_real(*v)),
            Value::Blob(b) => json_string(b.iter().copied(), out),
            Value::Str(s) => json_string(s.bytes(), out),
            Value::BitArray { len, bits } => {
                let _ = write!(out, "[{}, {}]", len, decimal(bits));
            }
            Value::Array(items) => {
                out.push('[');
                for (i, item) in items.iter().enumerate() {
                    if i > 0 {
                        out.push_str(", ");
                    }
                    item.write_json(out);
                }
                out.push(']');
            }
            Value::Struct(fields) => {
                out.push('{');
                for (i, (key, value)) in fields.iter().enumerate() {
                    if i > 0 {
                        out.push_str(", ");
                    }
                    match key {
                        Key::Name(n) => json_string(n.bytes(), out),
                        Key::Int(v) => {
                            let _ = write!(out, "\"{v}\"");
                        }
                    }
                    out.push_str(": ");
                    value.write_json(out);
                }
                out.push('}');
            }
        }
    }
}

/// Bytes become characters the way latin-1 does, then json escapes them to ascii.
fn json_string(bytes: impl Iterator<Item = u8>, out: &mut String) {
    out.push('"');
    for byte in bytes {
        match byte {
            b'"' => out.push_str("\\\""),
            b'\\' => out.push_str("\\\\"),
            0x08 => out.push_str("\\b"),
            0x0c => out.push_str("\\f"),
            b'\n' => out.push_str("\\n"),
            b'\r' => out.push_str("\\r"),
            b'\t' => out.push_str("\\t"),
            0x20..=0x7e => out.push(byte as char),
            _ => {
                let _ = write!(out, "\\u{byte:04x}");
            }
        }
    }
    out.push('"');
}

fn json_real(v: f64) -> String {
    if v.is_nan() {
        return "NaN".into();
    }
    if v.is_infinite() {
        return if v > 0.0 { "Infinity".into() } else { "-Infinity".into() };
    }
    real_repr(v)
}

/// A float the way python's `repr` writes it: shortest round trip, exponent past 16 digits.
pub fn real_repr(v: f64) -> String {
    if v.is_nan() {
        return "nan".into();
    }
    if v.is_infinite() {
        return if v > 0.0 { "inf".into() } else { "-inf".into() };
    }
    if v == 0.0 {
        return if v.is_sign_negative() { "-0.0".into() } else { "0.0".into() };
    }

    let shortest = format!("{v:e}");
    let (mantissa, exponent) = shortest.split_once('e').unwrap();
    let point = exponent.parse::<i32>().unwrap() + 1;
    let sign = if mantissa.starts_with('-') { "-" } else { "" };
    let digits: String = mantissa.chars().filter(char::is_ascii_digit).collect();

    if point <= -4 || point > 16 {
        let tail = match digits.len() {
            1 => String::new(),
            _ => format!(".{}", &digits[1..]),
        };
        return format!(
            "{sign}{}{tail}e{}{:02}",
            &digits[..1],
            sign_of(point - 1),
            (point - 1).abs()
        );
    }
    if point <= 0 {
        return format!("{sign}0.{}{digits}", "0".repeat(-point as usize));
    }
    let point = point as usize;
    if point >= digits.len() {
        return format!("{sign}{digits}{}.0", "0".repeat(point - digits.len()));
    }
    format!("{sign}{}.{}", &digits[..point], &digits[point..])
}

fn sign_of(exponent: i32) -> char {
    if exponent < 0 { '-' } else { '+' }
}

/// Decimal digits of a big-endian magnitude of any width.
pub fn decimal(bytes: &[u8]) -> String {
    let mut digits: Vec<u8> = vec![0];
    for &byte in bytes {
        let mut carry = byte as u32;
        for digit in digits.iter_mut().rev() {
            let v = (*digit as u32) * 256 + carry;
            *digit = (v % 10) as u8;
            carry = v / 10;
        }
        while carry > 0 {
            digits.insert(0, (carry % 10) as u8);
            carry /= 10;
        }
    }
    let start = digits.iter().position(|&d| d != 0).unwrap_or(digits.len() - 1);
    digits[start..].iter().map(|d| (b'0' + d) as char).collect()
}

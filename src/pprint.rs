//! Output shaped like python's `pprint.pprint(value, width=120)`, which is what
//! the original CLI prints. Long blobs stay on one line instead of wrapping.

use std::fmt::Write as _;

use crate::value::{Key, Value, decimal, real_repr};

const INDENT: usize = 1;

pub fn pformat(value: &Value, width: usize) -> String {
    let mut out = String::new();
    format(value, 0, 0, width, &mut out);
    out
}

fn format(value: &Value, indent: usize, allowance: usize, width: usize, out: &mut String) {
    let flat = repr(value);
    if flat.len() <= width.saturating_sub(indent + allowance) {
        out.push_str(&flat);
        return;
    }
    match value {
        Value::Struct(fields) if !fields.is_empty() => {
            format_struct(fields, indent, allowance, width, out)
        }
        Value::Array(items) if !items.is_empty() => {
            format_items(items, indent, allowance, width, out)
        }
        Value::Blob(bytes) if bytes.len() > 4 => format_bytes(bytes, indent, allowance, width, out),
        Value::BitArray { len, bits } => {
            let _ = write!(out, "({},\n{}{})", len, " ".repeat(indent + INDENT), decimal(bits));
        }
        _ => out.push_str(&flat),
    }
}

fn format_struct(
    fields: &[(Key, Value)],
    indent: usize,
    allowance: usize,
    width: usize,
    out: &mut String,
) {
    out.push('{');
    let indent = indent + INDENT;
    let allowance = allowance + 1;
    let sorted = sorted_fields(fields);
    let last = sorted.len() - 1;
    for (i, (key, value)) in sorted.iter().enumerate() {
        let key = key_repr(key);
        out.push_str(&key);
        out.push_str(": ");
        let allowance = if i == last { allowance } else { 1 };
        format(value, indent + key.len() + 2, allowance, width, out);
        if i != last {
            out.push_str(",\n");
            out.push_str(&" ".repeat(indent));
        }
    }
    out.push('}');
}

fn format_items(items: &[Value], indent: usize, allowance: usize, width: usize, out: &mut String) {
    out.push('[');
    let indent = indent + INDENT;
    let allowance = allowance + 1;
    let last = items.len() - 1;
    for (i, item) in items.iter().enumerate() {
        format(item, indent, if i == last { allowance } else { 1 }, width, out);
        if i != last {
            out.push_str(",\n");
            out.push_str(&" ".repeat(indent));
        }
    }
    out.push(']');
}

/// A blob too long for the line breaks into four-byte chunks, one literal per line.
fn format_bytes(bytes: &[u8], indent: usize, allowance: usize, width: usize, out: &mut String) {
    let separator = format!("\n{}", " ".repeat(indent));
    let mut width = width.saturating_sub(indent);
    let last = bytes.len() / 4 * 4;

    let mut parts = Vec::new();
    let mut current = 0..0;
    for start in (0..bytes.len()).step_by(4) {
        let end = (start + 4).min(bytes.len());
        if start == last {
            width = width.saturating_sub(allowance);
        }
        if bytes_repr(&bytes[current.start..end]).len() > width {
            if !current.is_empty() {
                parts.push(bytes_repr(&bytes[current.clone()]));
            }
            current = start..end;
        } else {
            current = current.start..end;
        }
    }
    if !current.is_empty() {
        parts.push(bytes_repr(&bytes[current]));
    }
    out.push_str(&parts.join(&separator));
}

/// One line, the way python's `repr` writes it.
pub fn repr(value: &Value) -> String {
    let mut out = String::new();
    match value {
        Value::Null => out.push_str("None"),
        Value::Bool(b) => out.push_str(if *b { "True" } else { "False" }),
        Value::Int(v) => {
            let _ = write!(out, "{v}");
        }
        Value::Real(v) => out.push_str(&real_repr(*v)),
        Value::Blob(bytes) => out.push_str(&bytes_repr(bytes)),
        Value::Str(s) => out.push_str(&str_repr(s.as_bytes(), "")),
        Value::BitArray { len, bits } => {
            let _ = write!(out, "({}, {})", len, decimal(bits));
        }
        Value::Array(items) => {
            out.push('[');
            for (i, item) in items.iter().enumerate() {
                if i > 0 {
                    out.push_str(", ");
                }
                out.push_str(&repr(item));
            }
            out.push(']');
        }
        Value::Struct(fields) => {
            out.push('{');
            let sorted = sorted_fields(fields);
            for (i, (key, value)) in sorted.iter().enumerate() {
                if i > 0 {
                    out.push_str(", ");
                }
                out.push_str(&key_repr(key));
                out.push_str(": ");
                out.push_str(&repr(value));
            }
            out.push('}');
        }
    }
    out
}

fn sorted_fields(fields: &[(Key, Value)]) -> Vec<&(Key, Value)> {
    let mut sorted: Vec<&(Key, Value)> = fields.iter().collect();
    sorted.sort_by(|a, b| a.0.cmp(&b.0));
    sorted
}

fn key_repr(key: &Key) -> String {
    match key {
        Key::Name(name) => str_repr(name.as_bytes(), ""),
        Key::Int(v) => v.to_string(),
    }
}

fn bytes_repr(bytes: &[u8]) -> String {
    str_repr(bytes, "b")
}

fn str_repr(bytes: &[u8], prefix: &str) -> String {
    let quote = if bytes.contains(&b'\'') && !bytes.contains(&b'"') { '"' } else { '\'' };
    let mut out = String::from(prefix);
    out.push(quote);
    for &byte in bytes {
        match byte {
            b'\\' => out.push_str("\\\\"),
            b'\n' => out.push_str("\\n"),
            b'\r' => out.push_str("\\r"),
            b'\t' => out.push_str("\\t"),
            b if b == quote as u8 => {
                out.push('\\');
                out.push(quote);
            }
            0x20..=0x7e => out.push(byte as char),
            _ => {
                let _ = write!(out, "\\x{byte:02x}");
            }
        }
    }
    out.push(quote);
    out
}

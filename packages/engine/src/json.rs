//! JSON text and values as Python writes them, as the core of earlier versions was: a file that is written again stays the same, and so do the
//! keys and fingerprints made from such text.

use std::io::{self, Write};

use serde::Serialize;
use serde_json::Value;
use serde_json::ser::{Formatter, PrettyFormatter, Serializer};

/// `json.dumps(value, ensure_ascii=False)`: one line, with a space after `,` and `:`.
pub fn line(value: &Value) -> String {
    struct Spaced;
    impl Formatter for Spaced {
        fn begin_array_value<W: ?Sized + Write>(&mut self, out: &mut W, first: bool) -> io::Result<()> {
            if first { Ok(()) } else { out.write_all(b", ") }
        }
        fn begin_object_key<W: ?Sized + Write>(&mut self, out: &mut W, first: bool) -> io::Result<()> {
            if first { Ok(()) } else { out.write_all(b", ") }
        }
        fn begin_object_value<W: ?Sized + Write>(&mut self, out: &mut W) -> io::Result<()> {
            out.write_all(b": ")
        }
        fn write_f64<W: ?Sized + Write>(&mut self, out: &mut W, value: f64) -> io::Result<()> {
            out.write_all(float(value).as_bytes())
        }
    }
    let mut out = Vec::new();
    value.serialize(&mut Serializer::with_formatter(&mut out, Spaced)).expect("a JSON value, written to memory");
    String::from_utf8(out).expect("JSON is UTF-8")
}

/// `json.dumps(value, ensure_ascii=False, indent=indent)`.
pub fn indented(value: &Value, indent: usize) -> String {
    struct Indented<'a>(PrettyFormatter<'a>);
    impl Formatter for Indented<'_> {
        fn begin_array<W: ?Sized + Write>(&mut self, out: &mut W) -> io::Result<()> {
            self.0.begin_array(out)
        }
        fn end_array<W: ?Sized + Write>(&mut self, out: &mut W) -> io::Result<()> {
            self.0.end_array(out)
        }
        fn begin_array_value<W: ?Sized + Write>(&mut self, out: &mut W, first: bool) -> io::Result<()> {
            self.0.begin_array_value(out, first)
        }
        fn end_array_value<W: ?Sized + Write>(&mut self, out: &mut W) -> io::Result<()> {
            self.0.end_array_value(out)
        }
        fn begin_object<W: ?Sized + Write>(&mut self, out: &mut W) -> io::Result<()> {
            self.0.begin_object(out)
        }
        fn end_object<W: ?Sized + Write>(&mut self, out: &mut W) -> io::Result<()> {
            self.0.end_object(out)
        }
        fn begin_object_key<W: ?Sized + Write>(&mut self, out: &mut W, first: bool) -> io::Result<()> {
            self.0.begin_object_key(out, first)
        }
        fn begin_object_value<W: ?Sized + Write>(&mut self, out: &mut W) -> io::Result<()> {
            self.0.begin_object_value(out)
        }
        fn end_object_value<W: ?Sized + Write>(&mut self, out: &mut W) -> io::Result<()> {
            self.0.end_object_value(out)
        }
        fn write_f64<W: ?Sized + Write>(&mut self, out: &mut W, value: f64) -> io::Result<()> {
            out.write_all(float(value).as_bytes())
        }
    }
    let (step, mut out) = (" ".repeat(indent), Vec::new());
    let formatter = Indented(PrettyFormatter::with_indent(step.as_bytes()));
    value.serialize(&mut Serializer::with_formatter(&mut out, formatter)).expect("a JSON value, written to memory");
    String::from_utf8(out).expect("JSON is UTF-8")
}

/// A number as Python prints it: `1e-05` and not `0.00001`, `1e+16` and not `1e16`.
fn float(value: f64) -> String {
    let scientific = format!("{value:e}");
    let (digits, exponent) = scientific.split_once('e').expect("the format has an exponent");
    let exponent: i32 = exponent.parse().expect("the exponent is a number");
    if (-4..16).contains(&exponent) {
        format!("{value:?}")
    } else {
        format!("{digits}e{}{:02}", if exponent < 0 { '-' } else { '+' }, exponent.abs())
    }
}

/// `round(value, digits)` of Python: the decimal closest to the exact binary value.
pub fn round(value: f64, digits: usize) -> f64 {
    format!("{value:.digits$}").parse().expect("a number just printed")
}

/// A value as Python's `repr` shows it, for messages that quote a wrong value.
pub fn repr(value: &Value) -> String {
    match value {
        Value::Null => "None".into(),
        Value::Bool(true) => "True".into(),
        Value::Bool(false) => "False".into(),
        Value::String(text) if text.contains('\'') && !text.contains('"') => format!("\"{}\"", text.escape_debug().to_string().replace("\\'", "'")),
        Value::String(text) => format!("'{}'", text.escape_debug().to_string().replace("\\\"", "\"")),
        Value::Array(items) => format!("[{}]", items.iter().map(repr).collect::<Vec<_>>().join(", ")),
        Value::Object(map) => {
            let items = map.iter().map(|(key, value)| format!("{}: {}", repr(&Value::from(key.as_str())), repr(value)));
            format!("{{{}}}", items.collect::<Vec<_>>().join(", "))
        }
        Value::Number(_) => line(value),
    }
}

/// A value as Python's `str` shows it: a text as it is, the rest like [`repr`].
pub fn text(value: &Value) -> String {
    value.as_str().map_or_else(|| repr(value), str::to_owned)
}

/// Whether Python's `if value:` holds.
pub fn truthy(value: &Value) -> bool {
    match value {
        Value::Null => false,
        Value::Bool(value) => *value,
        Value::Number(number) => number.as_f64() != Some(0.0),
        Value::String(text) => !text.is_empty(),
        Value::Array(items) => !items.is_empty(),
        Value::Object(map) => !map.is_empty(),
    }
}

//! Shapes of JSON documents.
//!
//! JSON built in SQL (`jsonb_build_object()`, `jsonb_agg()`, `to_jsonb()`, ...) has a
//! structure the query spells out. Drivers decode it into native values (dictionaries and
//! lists in Python), so the shape is what a row type is checked against.

use std::fmt::Write;

/// A value inside a JSON document, with whether it can be `null`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct JsonValue {
    /// The shape of the value when it is not `null`.
    pub shape: JsonShape,
    /// Whether the value can be `null`.
    pub nullable: bool,
}

impl JsonValue {
    /// A value of `shape` that can be `null` when `nullable`.
    pub fn new(shape: JsonShape, nullable: bool) -> Self {
        Self { shape, nullable }
    }

    /// The value that is `a` or `b`, such as the result of `COALESCE(a, b)`. A `null` is a
    /// nullable value of the other shape, so `[1, null]` holds nullable integers.
    pub fn unify(a: &JsonValue, b: &JsonValue) -> JsonValue {
        match (&a.shape, &b.shape) {
            (JsonShape::Null, _) => JsonValue::new(b.shape.clone(), true),
            (_, JsonShape::Null) => JsonValue::new(a.shape.clone(), true),
            _ => JsonValue::new(a.shape.unify(&b.shape), a.nullable || b.nullable),
        }
    }

    fn normalized(self) -> JsonValue {
        if self.shape == JsonShape::Null {
            JsonValue::new(JsonShape::Any, true)
        } else {
            self
        }
    }
}

/// A member of a JSON object.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct JsonField {
    /// The member's key.
    pub name: String,
    /// The member's value.
    pub value: JsonValue,
    /// Whether the member can be missing from the object.
    pub optional: bool,
}

/// The shape of a JSON value.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum JsonShape {
    /// Any JSON value: nothing is known.
    Any,
    /// No value at all: the elements of an empty array.
    Never,
    /// The JSON `null`.
    Null,
    /// A JSON `true` or `false`.
    Boolean,
    /// A number known to be integral.
    Integer,
    /// Any JSON number.
    Number,
    /// A JSON string.
    String,
    /// One of these strings: an enum label or a value a `CHECK` allows.
    Strings(Vec<String>),
    /// One of these integers, as a `CHECK` allows.
    Integers(Vec<i64>),
    /// An array whose elements all have one shape.
    Array(Box<JsonValue>),
    /// An object with known members.
    Object(Vec<JsonField>),
    /// An object with arbitrary keys, such as `jsonb_object_agg()` builds.
    Map(Box<JsonValue>),
}

const MAX_DEPTH: usize = 32;

impl JsonShape {
    /// The shape of a JSON text such as `'[]'` or `'{"a": 1}'`, or `None` if it isn't JSON.
    ///
    /// ```
    /// use sqlty_sql::json::JsonShape;
    /// assert!(JsonShape::of_literal("[1, 2]").is_some());
    /// assert!(JsonShape::of_literal("{").is_none());
    /// ```
    pub fn of_literal(text: &str) -> Option<JsonShape> {
        let mut parser = Literal {
            bytes: text.as_bytes(),
            at: 0,
        };
        let shape = parser.value(0)?;
        parser.skip_space();
        (parser.at == parser.bytes.len()).then_some(shape)
    }

    /// The narrowest shape covering `self` and `other`: an integer and a number make a
    /// number, two objects merge their members, and unrelated shapes make `Any`.
    pub fn unify(&self, other: &JsonShape) -> JsonShape {
        match (self, other) {
            (a, b) if a == b => a.clone(),
            (JsonShape::Never, x) | (x, JsonShape::Never) => x.clone(),
            (JsonShape::Strings(a), JsonShape::Strings(b)) => JsonShape::Strings(merged(a, b)),
            (JsonShape::Integers(a), JsonShape::Integers(b)) => JsonShape::Integers(merged(a, b)),
            (JsonShape::Strings(_), b) => JsonShape::String.unify(b),
            (a, JsonShape::Strings(_)) => a.unify(&JsonShape::String),
            (JsonShape::Integers(_), b) => JsonShape::Integer.unify(b),
            (a, JsonShape::Integers(_)) => a.unify(&JsonShape::Integer),
            (JsonShape::Integer, JsonShape::Number) | (JsonShape::Number, JsonShape::Integer) => {
                JsonShape::Number
            }
            (JsonShape::Array(a), JsonShape::Array(b)) => {
                JsonShape::Array(Box::new(JsonValue::unify(a, b)))
            }
            (JsonShape::Object(a), JsonShape::Object(b)) => JsonShape::Object(unify_fields(a, b)),
            (JsonShape::Map(values), JsonShape::Object(fields))
            | (JsonShape::Object(fields), JsonShape::Map(values))
                if fields.is_empty() =>
            {
                JsonShape::Map(values.clone())
            }
            (JsonShape::Map(a), JsonShape::Map(b)) => {
                JsonShape::Map(Box::new(JsonValue::unify(a, b)))
            }
            _ => JsonShape::Any,
        }
    }

    /// The shape as JSON text, for Python to read: a scalar is its name (`"integer"`), labels
    /// `{"strings": [str, ...]}` or `{"integers": [int, ...]}`, an
    /// array `{"array": V}`, a map `{"map": V}` and an object `{"object": [F, ...]}`, where
    /// a value `V` is `{"shape": S, "nullable": bool}` and a member `F` is
    /// `{"name": str, "value": V, "optional": bool}`.
    pub fn to_json(&self) -> String {
        let mut out = String::new();
        self.write(&mut out);
        out
    }

    fn write(&self, out: &mut String) {
        let scalar = |name: &str| format!("\"{name}\"");
        match self {
            JsonShape::Any => out.push_str(&scalar("any")),
            JsonShape::Never => out.push_str(&scalar("never")),
            JsonShape::Null => out.push_str(&scalar("null")),
            JsonShape::Boolean => out.push_str(&scalar("boolean")),
            JsonShape::Integer => out.push_str(&scalar("integer")),
            JsonShape::Number => out.push_str(&scalar("number")),
            JsonShape::String => out.push_str(&scalar("string")),
            JsonShape::Strings(labels) => {
                out.push_str("{\"strings\":[");
                for (i, label) in labels.iter().enumerate() {
                    if i > 0 {
                        out.push(',');
                    }
                    write_string(out, label);
                }
                out.push_str("]}");
            }
            JsonShape::Integers(labels) => {
                let labels: Vec<String> = labels.iter().map(i64::to_string).collect();
                let _ = write!(out, "{{\"integers\":[{}]}}", labels.join(","));
            }
            JsonShape::Array(value) => {
                out.push_str("{\"array\":");
                value.write(out);
                out.push('}');
            }
            JsonShape::Map(value) => {
                out.push_str("{\"map\":");
                value.write(out);
                out.push('}');
            }
            JsonShape::Object(fields) => {
                out.push_str("{\"object\":[");
                for (i, field) in fields.iter().enumerate() {
                    if i > 0 {
                        out.push(',');
                    }
                    out.push_str("{\"name\":");
                    write_string(out, &field.name);
                    out.push_str(",\"value\":");
                    field.value.write(out);
                    let _ = write!(out, ",\"optional\":{}}}", field.optional);
                }
                out.push_str("]}");
            }
        }
    }
}

impl JsonValue {
    fn write(&self, out: &mut String) {
        out.push_str("{\"shape\":");
        self.shape.write(out);
        let _ = write!(out, ",\"nullable\":{}}}", self.nullable);
    }
}

fn write_string(out: &mut String, text: &str) {
    out.push('"');
    for c in text.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            c if (c as u32) < 0x20 => {
                let _ = write!(out, "\\u{:04x}", c as u32);
            }
            c => out.push(c),
        }
    }
    out.push('"');
}

fn merged<T: Clone + PartialEq>(a: &[T], b: &[T]) -> Vec<T> {
    let mut all = a.to_vec();
    all.extend(b.iter().filter(|label| !a.contains(label)).cloned());
    all
}

fn unify_fields(a: &[JsonField], b: &[JsonField]) -> Vec<JsonField> {
    let mut fields: Vec<JsonField> = a
        .iter()
        .map(|field| match b.iter().find(|f| f.name == field.name) {
            Some(other) => JsonField {
                name: field.name.clone(),
                value: JsonValue::unify(&field.value, &other.value),
                optional: field.optional || other.optional,
            },
            None => JsonField {
                optional: true,
                ..field.clone()
            },
        })
        .collect();
    fields.extend(
        b.iter()
            .filter(|field| !a.iter().any(|f| f.name == field.name))
            .map(|field| JsonField {
                optional: true,
                ..field.clone()
            }),
    );
    fields
}

struct Literal<'a> {
    bytes: &'a [u8],
    at: usize,
}

impl Literal<'_> {
    fn skip_space(&mut self) {
        while self.bytes.get(self.at).is_some_and(u8::is_ascii_whitespace) {
            self.at += 1;
        }
    }

    fn eat(&mut self, byte: u8) -> bool {
        self.skip_space();
        let found = self.bytes.get(self.at) == Some(&byte);
        if found {
            self.at += 1;
        }
        found
    }

    fn keyword(&mut self, word: &str, shape: JsonShape) -> Option<JsonShape> {
        let end = self.at + word.len();
        if self.bytes.get(self.at..end)? == word.as_bytes() {
            self.at = end;
            Some(shape)
        } else {
            None
        }
    }

    fn value(&mut self, depth: usize) -> Option<JsonShape> {
        if depth > MAX_DEPTH {
            return None;
        }
        self.skip_space();
        match *self.bytes.get(self.at)? {
            b'n' => self.keyword("null", JsonShape::Null),
            b't' => self.keyword("true", JsonShape::Boolean),
            b'f' => self.keyword("false", JsonShape::Boolean),
            b'"' => self.string().map(|_| JsonShape::String),
            b'[' => self.array(depth),
            b'{' => self.object(depth),
            b'-' | b'0'..=b'9' => self.number(),
            _ => None,
        }
    }

    fn number(&mut self) -> Option<JsonShape> {
        let start = self.at;
        while self
            .bytes
            .get(self.at)
            .is_some_and(|b| matches!(b, b'-' | b'+' | b'.' | b'e' | b'E' | b'0'..=b'9'))
        {
            self.at += 1;
        }
        let text = std::str::from_utf8(&self.bytes[start..self.at]).ok()?;
        text.parse::<f64>().ok()?;
        Some(if text.contains(['.', 'e', 'E']) {
            JsonShape::Number
        } else {
            JsonShape::Integer
        })
    }

    fn string(&mut self) -> Option<String> {
        self.at += 1;
        let mut out = Vec::new();
        loop {
            let byte = *self.bytes.get(self.at)?;
            self.at += 1;
            match byte {
                b'"' => return String::from_utf8(out).ok(),
                b'\\' => {
                    let escape = *self.bytes.get(self.at)?;
                    self.at += 1;
                    match escape {
                        b'n' => out.push(b'\n'),
                        b't' => out.push(b'\t'),
                        b'r' => out.push(b'\r'),
                        b'b' => out.push(8),
                        b'f' => out.push(12),
                        b'"' | b'\\' | b'/' => out.push(escape),
                        b'u' => {
                            let hex = self.bytes.get(self.at..self.at + 4)?;
                            let code =
                                u32::from_str_radix(std::str::from_utf8(hex).ok()?, 16).ok()?;
                            self.at += 4;
                            let c = char::from_u32(code).unwrap_or('\u{fffd}');
                            out.extend_from_slice(c.to_string().as_bytes());
                        }
                        _ => return None,
                    }
                }
                byte => out.push(byte),
            }
        }
    }

    fn array(&mut self, depth: usize) -> Option<JsonShape> {
        self.at += 1;
        let mut element: Option<JsonValue> = None;
        if !self.eat(b']') {
            loop {
                let item = JsonValue::new(self.value(depth + 1)?, false);
                element = Some(match element {
                    Some(seen) => JsonValue::unify(&seen, &item),
                    None => item,
                });
                if self.eat(b']') {
                    break;
                }
                if !self.eat(b',') {
                    return None;
                }
            }
        }
        let element = element.unwrap_or_else(|| JsonValue::new(JsonShape::Never, false));
        Some(JsonShape::Array(Box::new(element.normalized())))
    }

    fn object(&mut self, depth: usize) -> Option<JsonShape> {
        self.at += 1;
        let mut fields: Vec<JsonField> = Vec::new();
        if !self.eat(b'}') {
            loop {
                self.skip_space();
                if self.bytes.get(self.at) != Some(&b'"') {
                    return None;
                }
                let name = self.string()?;
                if !self.eat(b':') {
                    return None;
                }
                let value = JsonValue::new(self.value(depth + 1)?, false).normalized();
                fields.retain(|field| field.name != name);
                fields.push(JsonField {
                    name,
                    value,
                    optional: false,
                });
                if self.eat(b'}') {
                    break;
                }
                if !self.eat(b',') {
                    return None;
                }
            }
        }
        Some(JsonShape::Object(fields))
    }
}

//! Shapes of JSON documents.
//!
//! JSON built in SQL (`jsonb_build_object()`, `jsonb_agg()`, `to_jsonb()`, ...) has a
//! structure the query spells out. Drivers decode it into native values (dictionaries and
//! lists in Python), so the shape is what a row type is checked against.

use std::fmt::Write;

use jiter::{Jiter, Peek};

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
        let mut jiter = Jiter::new(text.as_bytes());
        let peek = jiter.peek().ok()?;
        let shape = literal_value(&mut jiter, peek, 0)?;
        jiter.finish().ok().map(|()| shape)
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

fn literal_value(jiter: &mut Jiter, peek: Peek, depth: usize) -> Option<JsonShape> {
    if depth > MAX_DEPTH {
        return None;
    }
    Some(match peek {
        Peek::Null => jiter.known_null().map(|()| JsonShape::Null).ok()?,
        Peek::True | Peek::False => jiter.known_bool(peek).map(|_| JsonShape::Boolean).ok()?,
        Peek::String => jiter.known_skip(peek).map(|()| JsonShape::String).ok()?,
        Peek::Array => literal_array(jiter, depth)?,
        Peek::Object => literal_object(jiter, depth)?,
        _ => {
            let number = jiter.known_number_bytes(peek).ok()?;
            if number.iter().any(|b| matches!(b, b'.' | b'e' | b'E')) {
                JsonShape::Number
            } else {
                JsonShape::Integer
            }
        }
    })
}

fn literal_array(jiter: &mut Jiter, depth: usize) -> Option<JsonShape> {
    let mut element: Option<JsonValue> = None;
    let mut next = jiter.known_array().ok()?;
    while let Some(peek) = next {
        let item = JsonValue::new(literal_value(jiter, peek, depth + 1)?, false);
        element = Some(match element {
            Some(seen) => JsonValue::unify(&seen, &item),
            None => item,
        });
        next = jiter.array_step().ok()?;
    }
    let element = element.unwrap_or_else(|| JsonValue::new(JsonShape::Never, false));
    Some(JsonShape::Array(Box::new(element.normalized())))
}

fn literal_object(jiter: &mut Jiter, depth: usize) -> Option<JsonShape> {
    let mut fields: Vec<JsonField> = Vec::new();
    let mut key = jiter.known_object().ok()?.map(str::to_owned);
    while let Some(name) = key {
        let peek = jiter.peek().ok()?;
        let value = JsonValue::new(literal_value(jiter, peek, depth + 1)?, false).normalized();
        fields.retain(|field| field.name != name);
        fields.push(JsonField {
            name,
            value,
            optional: false,
        });
        key = jiter.next_key().ok()?.map(str::to_owned);
    }
    Some(JsonShape::Object(fields))
}

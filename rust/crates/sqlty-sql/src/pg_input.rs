//! Text PostgreSQL rejects as the input of a type, as its input functions (`int4in`,
//! `numeric_in`, `float8in`, `boolin`, `uuid_in`, `date_in`, ...) read it. Each check
//! accepts at least what the server does: date, time and interval text is rejected only
//! when it cannot hold a value at all, or is an ISO date or time out of range, and a date
//! when it is a time or a number with no year, month and day in any `DateStyle`.

mod containers;

use std::borrow::Cow;
use std::str::FromStr;

use jiter::JsonErrorType::{
    self, LoneLeadingSurrogateInHexEscape, NumberOutOfRange, RecursionLimitExceeded,
    UnexpectedEndOfHexEscape,
};
use jiter::{Jiter, JiterErrorType};

/// What is wrong with `text` sent for a parameter of `sql_type`, when PostgreSQL rejects it:
/// a type [`rejected`] names, a `json` document or an array literal.
pub fn problem(sql_type: &str, text: &str) -> Option<String> {
    if text.contains('\0') {
        return None;
    }
    match sql_type {
        "JSON" => (!json(text, &UNREAD)).then(|| "not valid JSON".to_string()),
        "JSONB" => (!json(text, &[NumberOutOfRange, RecursionLimitExceeded]))
            .then(|| "not valid JSON".to_string()),
        _ if sql_type.starts_with("ARRAY<") => {
            (!array_literal(text)).then(|| "no array literal".to_string())
        }
        _ => rejected(sql_type, text).map(|name| format!("not valid input for {name}")),
    }
}

const UNREAD: [JsonErrorType; 4] = [
    NumberOutOfRange,
    RecursionLimitExceeded,
    LoneLeadingSurrogateInHexEscape,
    UnexpectedEndOfHexEscape,
];

fn json(text: &str, unread: &[JsonErrorType]) -> bool {
    let mut document = Jiter::new(text.as_bytes());
    match document.next_skip().and_then(|()| document.finish()) {
        Ok(()) => true,
        Err(error) => {
            matches!(error.error_type, JiterErrorType::JsonError(kind) if unread.contains(&kind))
        }
    }
}

fn array_literal(text: &str) -> bool {
    let literal = trim(text);
    let items = match literal.split_once('=') {
        Some((ranges, items)) if ranges.starts_with('[') && trim(ranges).ends_with(']') => {
            trim(items)
        }
        _ => literal,
    };
    items.starts_with('{')
}

/// The name PostgreSQL gives `sql_type` in its error, when it rejects `text` as one.
pub fn rejected(sql_type: &str, text: &str) -> Option<Cow<'static, str>> {
    if text.contains('\0') {
        return None;
    }
    if sql_type.starts_with("ARRAY<") {
        let element = sql_type.trim_start_matches("ARRAY<").trim_end_matches('>');
        return (!containers::array(element, text)).then(|| match scalar(element, "") {
            Some((name, _)) => format!("{name}[]").into(),
            None => format!("{}[]", element.to_lowercase()).into(),
        });
    }
    let (name, valid) = scalar(sql_type, text)?;
    (!valid).then_some(name.into())
}

fn scalar(sql_type: &str, text: &str) -> Option<(&'static str, bool)> {
    let base = sql_type.split('(').next().unwrap_or(sql_type).trim_end();
    Some(match base {
        "SMALLINT" => ("smallint", integer(text, i16::MIN.into(), i16::MAX.into())),
        "INT" => ("integer", integer(text, i32::MIN.into(), i32::MAX.into())),
        "BIGINT" => ("bigint", integer(text, i64::MIN.into(), i64::MAX.into())),
        "DECIMAL" | "NUMERIC" => ("numeric", numeric(text)),
        "FLOAT" => ("real", float::<f32>(text)),
        "DOUBLE" => ("double precision", float::<f64>(text)),
        "BOOLEAN" => ("boolean", boolean(text)),
        "UUID" => ("uuid", uuid(text)),
        "DATE" => ("date", datetime(text, date_only)),
        "TIME" => ("time", datetime(text, time)),
        "TIMETZ" => ("time with time zone", datetime(text, |_| None)),
        "TIMESTAMP" => ("timestamp", datetime(text, timestamp)),
        "TIMESTAMPTZ" => ("timestamp with time zone", datetime(text, timestamp)),
        "INTERVAL" => ("interval", interval(text)),
        "JSON" => ("json", json(text, &UNREAD)),
        "JSONB" => (
            "jsonb",
            json(text, &[NumberOutOfRange, RecursionLimitExceeded]),
        ),
        "VARBINARY" => ("bytea", containers::bytea(text)),
        "BIT" => ("bit", containers::bits(text)),
        "VARBIT" => ("bit varying", containers::bits(text)),
        "INT4RANGE" => ("int4range", containers::range("INT", text)),
        "INT8RANGE" => ("int8range", containers::range("BIGINT", text)),
        "NUMRANGE" => ("numrange", containers::range("DECIMAL", text)),
        "DATERANGE" => ("daterange", containers::range("DATE", text)),
        "TSRANGE" => ("tsrange", containers::range("TIMESTAMP", text)),
        "TSTZRANGE" => ("tstzrange", containers::range("TIMESTAMPTZ", text)),
        _ => return None,
    })
}

fn trim(text: &str) -> &str {
    text.trim_matches([' ', '\t', '\n', '\x0b', '\x0c', '\r'])
}

fn signed(text: &str) -> (bool, &str) {
    match text.as_bytes().first() {
        Some(b'-') => (true, &text[1..]),
        Some(b'+') => (false, &text[1..]),
        _ => (false, text),
    }
}

fn digits(text: &str, radix: u32, underscore_first: bool) -> Option<u128> {
    let mut value: u128 = 0;
    let mut any = false;
    let mut chars = text.chars().peekable();
    while let Some(c) = chars.next() {
        if c == '_' {
            if !any && !underscore_first {
                return None;
            }
            chars.peek().filter(|next| next.is_digit(radix))?;
            continue;
        }
        let digit = c.to_digit(radix)?;
        value = value
            .saturating_mul(radix.into())
            .saturating_add(digit.into());
        any = true;
    }
    any.then_some(value)
}

fn prefixed(text: &str) -> Option<(u32, &str)> {
    let radix = match text.get(..2)? {
        "0x" | "0X" => 16,
        "0o" | "0O" => 8,
        "0b" | "0B" => 2,
        _ => return None,
    };
    Some((radix, &text[2..]))
}

fn integer(text: &str, min: i128, max: i128) -> bool {
    let (negative, rest) = signed(trim(text));
    let value = match prefixed(rest) {
        Some((radix, rest)) => digits(rest, radix, true),
        None => digits(rest, 10, false),
    };
    value
        .and_then(|value| i128::try_from(value).ok())
        .map(|value| if negative { -value } else { value })
        .is_some_and(|value| (min..=max).contains(&value))
}

fn special(text: &str, words: &[&str]) -> bool {
    words.iter().any(|word| text.eq_ignore_ascii_case(word))
}

fn decimal(text: &str, underscores: bool) -> bool {
    let ok = |part: &str| {
        if underscores {
            digits(part, 10, false).is_some()
        } else {
            !part.is_empty() && part.bytes().all(|b| b.is_ascii_digit())
        }
    };
    let (mantissa, exponent) = match text.find(['e', 'E']) {
        Some(at) => (&text[..at], Some(signed(&text[at + 1..]).1)),
        None => (text, None),
    };
    let fits = match mantissa.split_once('.') {
        Some((whole, fraction)) => {
            (whole.is_empty() || ok(whole))
                && (fraction.is_empty() || ok(fraction))
                && !(whole.is_empty() && fraction.is_empty())
        }
        None => ok(mantissa),
    };
    fits && exponent.is_none_or(ok)
}

fn numeric(text: &str) -> bool {
    let text = trim(text);
    let (_, rest) = signed(text);
    special(text, &["nan"])
        || special(rest, &["infinity", "inf"])
        || match prefixed(rest) {
            Some((radix, rest)) => digits(rest, radix, true).is_some(),
            None => decimal(rest, true) && numeric_fits(rest),
        }
}

fn numeric_fits(text: &str) -> bool {
    let text = text.replace('_', "");
    let (mantissa, exponent) = text.split_once(['e', 'E']).unwrap_or((&text, "0"));
    let (negative, digits) = signed(exponent);
    let Some(exponent) = digits
        .parse::<i64>()
        .ok()
        .filter(|e| *e <= i64::from(i32::MAX / 2))
        .map(|e| if negative { -e } else { e })
    else {
        return false;
    };
    let (whole, fraction) = mantissa.split_once('.').unwrap_or((mantissa, ""));
    let scale = (fraction.len() as i64 - exponent).max(0);
    let first = match whole.find(|c: char| c != '0') {
        Some(at) => Some((whole.len() - at - 1) as i64),
        None => fraction.find(|c: char| c != '0').map(|at| -(at as i64) - 1),
    };
    scale <= 16383 && first.is_none_or(|first| first + exponent <= 131_071)
}

fn float<F: FromStr + Into<f64>>(text: &str) -> bool {
    let (_, rest) = signed(trim(text));
    if special(rest, &["infinity", "inf", "nan"])
        || rest
            .get(..4)
            .is_some_and(|nan| nan.eq_ignore_ascii_case("nan("))
            && rest.ends_with(')')
            && rest[4..rest.len() - 1]
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b == b'_')
    {
        return true;
    }
    match rest.get(..2) {
        Some("0x" | "0X") => {
            let hex = &rest[2..];
            let (mantissa, exponent) = match hex.find(['p', 'P']) {
                Some(at) => (&hex[..at], Some(signed(&hex[at + 1..]).1)),
                None => (hex, None),
            };
            let (whole, fraction) = mantissa.split_once('.').unwrap_or((mantissa, ""));
            let hex_digits = |part: &str| part.bytes().all(|b| b.is_ascii_hexdigit());
            hex_digits(whole)
                && hex_digits(fraction)
                && !(whole.is_empty() && fraction.is_empty())
                && exponent.is_none_or(|e| !e.is_empty() && e.bytes().all(|b| b.is_ascii_digit()))
        }
        _ => decimal(rest, false) && in_range::<F>(rest),
    }
}

fn in_range<F: FromStr + Into<f64>>(text: &str) -> bool {
    let mantissa = text.split(['e', 'E']).next().unwrap_or(text);
    let zero = !mantissa.bytes().any(|b| (b'1'..=b'9').contains(&b));
    text.parse::<F>().is_ok_and(|value| {
        let value: f64 = value.into();
        value.is_finite() && (value != 0.0 || zero)
    })
}

fn boolean(text: &str) -> bool {
    let text = trim(text).to_ascii_lowercase();
    let prefix = |word: &str, least: usize| text.len() >= least && word.starts_with(&text);
    prefix("true", 1)
        || prefix("false", 1)
        || prefix("yes", 1)
        || prefix("no", 1)
        || prefix("on", 2)
        || prefix("off", 2)
        || text == "1"
        || text == "0"
}

fn uuid(text: &str) -> bool {
    let (braced, mut rest) = match text.strip_prefix('{') {
        Some(rest) => (true, rest.as_bytes()),
        None => (false, text.as_bytes()),
    };
    for byte in 0..16 {
        match rest {
            [a, b, tail @ ..] if a.is_ascii_hexdigit() && b.is_ascii_hexdigit() => rest = tail,
            _ => return false,
        }
        if byte % 2 == 1 && byte < 15 {
            if let [b'-', tail @ ..] = rest {
                rest = tail;
            }
        }
    }
    if braced {
        match rest {
            [b'}', tail @ ..] => rest = tail,
            _ => return false,
        }
    }
    rest.is_empty()
}

const SPECIAL: [&str; 7] = [
    "epoch",
    "infinity",
    "now",
    "today",
    "tomorrow",
    "yesterday",
    "allballs",
];

fn datetime(text: &str, iso: fn(&str) -> Option<bool>) -> bool {
    let text = trim(text);
    if text.is_empty() {
        return false;
    }
    if !text.bytes().any(|b| b.is_ascii_digit()) {
        return text
            .split(|c: char| !c.is_ascii_alphabetic() && !matches!(c, '-' | '.' | '/'))
            .any(|word| special(word.trim_start_matches(['+', '-']), &SPECIAL));
    }
    iso(text).unwrap_or(true)
}

fn number(text: &str) -> Option<u32> {
    text.bytes()
        .all(|b| b.is_ascii_digit())
        .then(|| text.parse().ok())
        .flatten()
}

fn date(text: &str) -> Option<bool> {
    let bytes = text.as_bytes();
    if bytes.len() != 10 || bytes[4] != b'-' || bytes[7] != b'-' {
        return None;
    }
    let (year, month, day) = (
        number(&text[..4])?,
        number(&text[5..7])?,
        number(&text[8..])?,
    );
    if year == 0 {
        return None;
    }
    let leap = year % 4 == 0 && (year % 100 != 0 || year % 400 == 0);
    let days = match month {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        4 | 6 | 9 | 11 => 30,
        2 if leap => 29,
        2 => 28,
        _ => return Some(false),
    };
    Some((1..=days).contains(&day))
}

fn date_only(text: &str) -> Option<bool> {
    if time_or_lone_number(text) {
        return Some(false);
    }
    date(text)
}

fn time_or_lone_number(text: &str) -> bool {
    let all_digits = |part: &str| !part.is_empty() && part.bytes().all(|b| b.is_ascii_digit());
    if all_digits(text) {
        return text.len() <= 5;
    }
    if let Some((hour, rest)) = text.split_once(':') {
        return all_digits(hour)
            && hour.len() <= 2
            && rest
                .bytes()
                .all(|b| b.is_ascii_digit() || matches!(b, b':' | b'.'));
    }
    text.split_once('.').is_some_and(|(whole, fraction)| {
        all_digits(whole) && all_digits(fraction) && fraction.len() != 3
    })
}

fn time(text: &str) -> Option<bool> {
    let (clock, fraction) = text.split_once('.').unwrap_or((text, "0"));
    if fraction.is_empty() || !fraction.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    let parts: Vec<u32> = clock
        .split(':')
        .map(|part| number(part).filter(|_| part.len() == 2))
        .collect::<Option<_>>()?;
    if !(2..=3).contains(&parts.len()) || parts.len() == 2 && text.contains('.') {
        return None;
    }
    let (hour, minute, second) = (parts[0], parts[1], parts.get(2).copied().unwrap_or(0));
    let midnight = hour == 24 && minute == 0 && second == 0 && fraction.bytes().all(|b| b == b'0');
    Some(midnight || (hour < 24 && minute < 60 && second <= 60))
}

fn timestamp(text: &str) -> Option<bool> {
    match text.get(10..11) {
        None => date(text),
        Some(" " | "T") if !text[11..].bytes().any(|b| b.is_ascii_alphabetic()) => {
            Some(date(&text[..10])? && time(&text[11..])?)
        }
        Some(_) => None,
    }
}

fn interval(text: &str) -> bool {
    let text = trim(text);
    !text.is_empty()
        && (text.bytes().any(|b| b.is_ascii_digit() || b == b'.')
            || text.starts_with(['P', 'p'])
            || text
                .split(|c: char| !c.is_ascii_alphabetic())
                .any(|word| special(word, &["infinity"])))
}

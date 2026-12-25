use super::{date, rejected, special, trim};

pub(super) fn bytea(text: &str) -> bool {
    match text.strip_prefix("\\x") {
        Some(hex) => hex_pairs(hex.as_bytes()),
        None => escaped_bytes(text.as_bytes()),
    }
}

fn hex_pairs(mut rest: &[u8]) -> bool {
    loop {
        rest = match rest {
            [] => return true,
            [b' ' | b'\n' | b'\t' | b'\r', tail @ ..] => tail,
            [a, b, tail @ ..] if a.is_ascii_hexdigit() && b.is_ascii_hexdigit() => tail,
            _ => return false,
        }
    }
}

fn escaped_bytes(mut rest: &[u8]) -> bool {
    loop {
        rest = match rest {
            [] => return true,
            [b'\\', b'\\', tail @ ..]
            | [b'\\', b'0'..=b'3', b'0'..=b'7', b'0'..=b'7', tail @ ..] => tail,
            [b'\\', ..] => return false,
            [_, tail @ ..] => tail,
        }
    }
}

pub(super) fn bits(text: &str) -> bool {
    match text.strip_prefix(['x', 'X']) {
        Some(hex) => hex.bytes().all(|b| b.is_ascii_hexdigit()),
        None => text
            .strip_prefix(['b', 'B'])
            .unwrap_or(text)
            .bytes()
            .all(|b| matches!(b, b'0' | b'1')),
    }
}

pub(super) fn range(subtype: &str, text: &str) -> bool {
    let text = trim(text);
    if special(text, &["empty"]) {
        return true;
    }
    let Some(body) = text.strip_prefix(['[', '(']) else {
        return false;
    };
    let Some((lower, b',', rest)) = bound(body) else {
        return false;
    };
    let Some((upper, b')' | b']', "")) = bound(rest) else {
        return false;
    };
    [&lower, &upper]
        .into_iter()
        .flatten()
        .all(|bound| rejected(subtype, bound).is_none())
        && !lower
            .zip(upper)
            .is_some_and(|(lower, upper)| reversed(subtype, &lower, &upper))
}

fn bound(text: &str) -> Option<(Option<String>, u8, &str)> {
    let mut value = String::new();
    let (mut quoted, mut present) = (false, false);
    let mut chars = text.char_indices().peekable();
    while let Some((at, c)) = chars.next() {
        match c {
            ',' | ')' | ']' if !quoted => {
                let rest = text.get(at + 1..)?;
                return Some((present.then_some(value), u8::try_from(c).ok()?, rest));
            }
            '\\' => value.push(chars.next()?.1),
            '"' if quoted && chars.next_if(|(_, next)| *next == '"').is_some() => value.push('"'),
            '"' => quoted = !quoted,
            c => value.push(c),
        }
        present = true;
    }
    None
}

fn reversed(subtype: &str, lower: &str, upper: &str) -> bool {
    let (lower, upper) = (trim(lower), trim(upper));
    if matches!(subtype, "INT" | "BIGINT" | "DECIMAL") {
        let numbers = lower.parse::<f64>().ok().zip(upper.parse().ok());
        return numbers.is_some_and(|(lower, upper)| lower > upper);
    }
    [lower, upper].map(date) == [Some(true); 2] && lower > upper
}

pub(super) fn array(element: &str, text: &str) -> bool {
    items(element, text).is_some()
}

fn items(element: &str, text: &str) -> Option<()> {
    let mut rest = skip_bounds(trim(text))?;
    let (mut depth, mut after_item, mut opened) = (0_usize, false, false);
    loop {
        rest = trim(rest);
        let next = rest.chars().next()?;
        let tail = rest.get(next.len_utf8()..)?;
        match next {
            '{' if !after_item => {
                (depth, opened, rest) = (depth + 1, true, tail);
                continue;
            }
            '}' if after_item || opened => {
                depth -= 1;
                if depth == 0 {
                    return tail.is_empty().then_some(());
                }
                (after_item, rest) = (true, tail);
            }
            ',' if after_item => (after_item, rest) = (false, tail),
            ',' | '}' => return None,
            _ if depth > 0 && !after_item => {
                let (item, tail) = item(rest)?;
                if item.is_some_and(|item| rejected(element, &item).is_some()) {
                    return None;
                }
                (after_item, rest) = (true, tail);
            }
            _ => return None,
        }
        opened = false;
    }
}

fn skip_bounds(text: &str) -> Option<&str> {
    match text.strip_prefix('[') {
        Some(bounds) => bounds.split_once('=').map(|(_, items)| items),
        None => Some(text),
    }
}

fn item(text: &str) -> Option<(Option<String>, &str)> {
    let quoted = text.strip_prefix('"');
    let body = quoted.unwrap_or(text);
    let mut value = String::new();
    let mut escaped = false;
    let mut chars = body.char_indices();
    while let Some((at, c)) = chars.next() {
        match c {
            '\\' => {
                value.push(chars.next()?.1);
                escaped = true;
            }
            '"' if quoted.is_some() => return Some((Some(value), body.get(at + 1..)?)),
            ',' | '}' if quoted.is_none() => {
                let plain = (!escaped && !special(trim(&value), &["null"]))
                    .then(|| trim(&value).to_string());
                return Some((plain, body.get(at..)?));
            }
            '"' | '{' if quoted.is_none() => return None,
            c => value.push(c),
        }
    }
    None
}

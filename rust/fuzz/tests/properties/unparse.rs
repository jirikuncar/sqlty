//! `ast.unparse` written in Rust (`sqlty_python::unparse`) against the one of Python:
//! generated expressions, float literals and f-/t-string interpolations unparse alike, and
//! unparsing what Rust wrote gives it back.

use std::sync::atomic::Ordering;
use std::sync::LazyLock;

use proptest::prelude::*;
use sqlty_python::unparse::LEGACY_FIELD_TEXT;

use crate::definitions::repr;
use crate::draw::{check, Draw};
use crate::python;

/// Field text read as the tokenizer of the interpreter does, as the extension sets it.
static LEGACY: LazyLock<()> = LazyLock::new(|| {
    let current = "import ast\nassert ast.parse(\"t'{a !r}'\").body[0].value.values[0].str != 'a'";
    LEGACY_FIELD_TEXT.store(python::run(current).is_err(), Ordering::Relaxed);
});

fn unparse(source: &str) -> Option<String> {
    LazyLock::force(&LEGACY);
    let parsed = sqlty_python::parse::expression(source)?;
    Some(sqlty_python::unparse::unparse(
        &parsed.syntax().body,
        source,
    ))
}

/// Python's `ast.unparse` of `source` is what Rust unparses, also from that output; skipped
/// where Python does not parse `source`.
fn same(source: &str) -> Result<(), TestCaseError> {
    let once = unparse(source);
    let twice = once.as_deref().and_then(unparse);
    let [once, twice] =
        [once, twice].map(|text| text.as_deref().map_or("None".into(), python::literal));
    let script = format!(
        "import ast, warnings\n\
         warnings.simplefilter('ignore')\n\
         try:\n    expected = ast.unparse(ast.parse({}, mode='eval').body)\n\
         except (SyntaxError, ValueError):\n    expected = None\n\
         assert expected is None or expected == {once}, (expected, {once})\n\
         assert expected is None or expected == {twice}, (expected, {twice})\n",
        python::literal(source)
    );
    python::run(&script).map_err(|error| TestCaseError::fail(format!("{error}\n{source}")))
}

/// Assigned in every Unicode version the two sides may carry; newer characters may print
/// escaped on one side only.
const CHARS: &[char] = &[
    'a',
    'b',
    '\'',
    '"',
    '\\',
    '\n',
    '\t',
    '\r',
    ' ',
    '{',
    '}',
    '%',
    'é',
    '\0',
    '\x7f',
    '\u{85}',
    '\u{a0}',
    '\u{ad}',
    '\u{378}',
    '\u{2028}',
    '\u{3000}',
    '\u{d7ff}',
    '\u{e000}',
    '\u{1f600}',
    '\u{e0001}',
];
const ATOMS: &[&str] = &[
    "a",
    "b.c",
    "None",
    "True",
    "...",
    "1",
    "0x1f",
    "1_0",
    "1.5",
    "1e100",
    "1e-7",
    "2j",
    "1.5e300j",
    "99999999999999999999",
    "0o17",
    "0b1",
    "1e999",
    ".5",
];
const BINARY: &[&str] = &[
    "+", "-", "*", "/", "//", "%", "@", "**", "<<", ">>", "|", "^", "&", "and", "or", "==", "!=",
    "<", "<=", ">", ">=", "is", "in", "is not", "not in",
];
const UNARY: &[&str] = &["-", "+", "~", "not ", "await ", "*"];

fn text(d: &mut Draw<'_>) -> String {
    d.list(0, 6, |d| d.pick(CHARS)).into_iter().collect()
}

/// A string literal of `text`, each character not ASCII printed as its escape when `escaped`,
/// as `repr` writes most of them.
fn literal(text: &str, escaped: bool) -> String {
    let mut out = String::new();
    for c in repr(text).chars() {
        match c as u32 {
            0 => out.push_str("\\x00"),
            0x20..=0x7e => out.push(c),
            _ if !escaped => out.push(c),
            n @ ..=0xff => out.push_str(&format!("\\x{n:02x}")),
            n @ ..=0xffff => out.push_str(&format!("\\u{n:04x}")),
            n => out.push_str(&format!("\\U{n:08x}")),
        }
    }
    out
}

fn bytes_repr(text: &str) -> String {
    let mut out = String::from("b'");
    for byte in text.bytes() {
        match byte {
            b'\\' => out.push_str("\\\\"),
            b'\'' => out.push_str("\\'"),
            b'\n' => out.push_str("\\n"),
            b'\r' => out.push_str("\\r"),
            b'\t' => out.push_str("\\t"),
            0x20..=0x7e => out.push(byte as char),
            _ => out.push_str(&format!("\\x{byte:02x}")),
        }
    }
    out + "'"
}

fn leaf(d: &mut Draw<'_>) -> String {
    match d.int(0, 4) {
        0 => d.pick(ATOMS).to_string(),
        1 => literal(&text(d), d.bool()),
        2 => format!("u{}", literal(&text(d), d.bool())),
        3 => bytes_repr(&text(d)),
        _ => format!(
            "{} {}",
            literal(&text(d), d.bool()),
            literal(&text(d), d.bool())
        ),
    }
}

fn expression(d: &mut Draw<'_>, leaves: &mut usize) -> String {
    if *leaves <= 1 || d.int(0, 2) == 0 {
        *leaves = leaves.saturating_sub(1);
        return leaf(d);
    }
    let a = expression(d, leaves);
    match d.int(0, 27) {
        0 => format!("{a} {} {}", d.pick(BINARY), expression(d, leaves)),
        1 => format!("({a}) {} ({})", d.pick(BINARY), expression(d, leaves)),
        2 => format!("{}{a}", d.pick(UNARY)),
        3 => format!("{}({a})", d.pick(UNARY)),
        4 => format!("lambda: {a}"),
        5 => format!("({a}).attr"),
        6 => format!("({a},)"),
        7 => format!("(yield {a})"),
        8 => format!("(yield from {a})"),
        9 => format!("f'{{ {a} }}' 'tail'"),
        i => {
            let b = expression(d, leaves);
            match i {
                10 => format!("{a} if {b} else {a}"),
                11 => format!("({a} if {b} else {a}) if {b} else {a}"),
                12 => format!("lambda x, /, y={a}, *z, k, **kw: {b}"),
                13 => format!("{a}[{b}]"),
                14 => format!("{a}[{b}, {b}]"),
                15 => format!("{a}[{b}:, ::{a}]"),
                16 => format!("{a}({b}, *{b}, k={a}, **{b})"),
                17 => format!("({a}, {b})"),
                18 => format!("[{a}, *{b}]"),
                19 => format!("{{{a}, {b}}}"),
                20 => format!("{{{a}: {b}, **{a}}}"),
                21 => format!("[{a} for x in {b} if x async for y, z in w]"),
                22 => format!("{{{a}: {b} for x in y}}"),
                23 => format!("f({a} for x in {b})"),
                24 => format!("(x := {a}, {b})"),
                25 => format!("f'{{{a}!r:>{{{b}}}}} {{x=}} {{{{'"),
                26 => format!("f\"\"\"{{{a}}}\n{{ {b} = :x}}\"\"\""),
                _ => format!("t'{{{a}!s}} {{{b}:{{w}}.2f}}'"),
            }
        }
    }
}

#[test]
fn expressions_unparse_as_python_does() {
    check(|d| expression(d, &mut 6), |source| same(&source));
}

#[test]
fn floats_unparse_as_python_does() {
    let case = |d: &mut Draw<'_>| {
        let value = f64::from_bits(d.int(0, usize::MAX) as u64).abs();
        let value = if value.is_finite() {
            value
        } else {
            d.int(0, 1 << 20) as f64 / 8.0
        };
        let spelled = match d.int(0, 3) {
            0 => format!("{value:?}"),
            1 => format!("{value}"),
            2 => format!("{value:e}"),
            _ => sqlty_python::unparse::repr_float(value),
        };
        spelled + if d.bool() { "j" } else { "" }
    };
    check(case, |source| same(&source));
}

const FIELD_PARTS: &[&str] = &[
    "x",
    "a + b",
    "a != b",
    "a!=b",
    "d['k']",
    "d[\"!\"]",
    "f(a, b)",
    "(a\n + b)",
    "a # c\n",
    "a +# '\n b",
    " x ",
    "x=",
    "x = ",
    "x!r",
    "x!s",
    "x:>3",
    "x!r:>3",
    "x=:y",
    "x=!a",
    "x:{w}",
    "x\r\n",
    "x:a\rb",
];

#[test]
fn interpolations_unparse_as_python_does() {
    let case = |d: &mut Draw<'_>| {
        let prefix = d.pick(&["f", "t", "F", "rf", "tr"]);
        let quote = d.pick(&["'''", "\"\"\""]);
        let parts: String = d
            .list(0, 8, |d| {
                if d.bool() {
                    d.pick(&["a", " ", "\r\n", "\r", "{{", "#", "'"])
                        .to_string()
                } else {
                    format!("{{{}}}", d.pick(FIELD_PARTS))
                }
            })
            .concat();
        format!("{prefix}{quote}{parts}{quote}")
    };
    check(case, |source| same(&source));
}

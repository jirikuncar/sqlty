use std::sync::{LazyLock, Mutex};

use proptest::prelude::*;
use sqlty_sql::pg_input::problem;

use crate::draw::{check, Draw};

const TYPES: [(&str, &str, bool); 17] = [
    ("SMALLINT", "smallint", true),
    ("INT", "integer", true),
    ("BIGINT", "bigint", true),
    ("NUMERIC", "numeric", true),
    ("FLOAT", "real", true),
    ("DOUBLE", "double precision", true),
    ("BOOLEAN", "boolean", true),
    ("UUID", "uuid", true),
    ("DATE", "date", false),
    ("TIME", "time", false),
    ("TIMETZ", "timetz", false),
    ("TIMESTAMP", "timestamp", false),
    ("TIMESTAMPTZ", "timestamptz", false),
    ("INTERVAL", "interval", false),
    ("JSON", "json", false),
    ("JSONB", "jsonb", false),
    ("ARRAY<INT>", "integer[]", false),
];

const SPACES: [&str; 5] = ["", "", " ", "\t", "\n "];
const SIGNS: [&str; 4] = ["", "", "-", "+"];
const LIMITS: [&str; 22] = [
    "32767",
    "32768",
    "2147483647",
    "2147483648",
    "9223372036854775807",
    "9223372036854775808",
    "340282346638528859811704183484516925440",
    "3.4028235e38",
    "3.4028236e38",
    "1e-45",
    "0.7e-45",
    "1.7976931348623157e308",
    "1.7976931348623159e308",
    "2.5e-324",
    "2.4e-324",
    "1e131071",
    "10e131071",
    "1e-16383",
    "0.5e-16383",
    "0e-16384",
    "0e1073741823",
    "0e1073741824",
];
const WORDS: [&str; 18] = [
    "true", "false", "yes", "no", "on", "off", "t", "f", "y", "n", "1", "0", "NaN", "inf",
    "Infinity", "infinity", "epoch", "allballs",
];
const MARKS: [&str; 10] = ["_", ".", "-", "+", "e", "E", "x", ":", " ", "0"];

fn digits(d: &mut Draw<'_>, alphabet: &str) -> String {
    let chars: Vec<char> = alphabet.chars().collect();
    let mut out = String::new();
    for i in 0..d.int(1, 6) {
        if i > 0 && d.int(0, 4) == 0 {
            out.push('_');
        }
        out.push(d.pick(&chars));
    }
    out
}

fn number(d: &mut Draw<'_>) -> String {
    match d.int(0, 6) {
        0 => d.pick(&LIMITS).to_string(),
        1 => {
            let prefix = d.pick(&["0x", "0X", "0o", "0b", "0B"]);
            let alphabet = d.pick(&["01", "01234567", "0123456789abcdefABCDEF", "9g"]);
            format!("{prefix}{}", digits(d, alphabet))
        }
        _ => {
            let mut out = String::new();
            if d.int(0, 4) != 0 {
                out.push_str(&digits(d, "0123456789"));
            }
            if d.bool() {
                out.push('.');
                if d.bool() {
                    out.push_str(&digits(d, "0123456789"));
                }
            }
            if d.int(0, 3) == 0 {
                out.push_str(d.pick(&["e", "E"]));
                out.push_str(d.pick(&SIGNS));
                if d.int(0, 4) != 0 {
                    out.push_str(&digits(d, "0123456789"));
                }
            }
            out
        }
    }
}

fn word(d: &mut Draw<'_>) -> String {
    let word = d.pick(&WORDS);
    let end = d.int(1, word.len());
    word[..end]
        .chars()
        .map(|c| match d.bool() {
            true => c.to_ascii_uppercase(),
            false => c,
        })
        .collect()
}

fn uuid(d: &mut Draw<'_>) -> String {
    let hex: Vec<char> = "0123456789abcdefABCDEF".chars().collect();
    let length = d.pick(&[32, 32, 31, 33]);
    let mut out = String::new();
    for i in 0..length {
        if i > 0 && i % 4 == 0 && d.int(0, 3) == 0 {
            out.push('-');
        }
        out.push(d.pick(&hex));
    }
    match d.int(0, 3) {
        0 => format!("{{{out}}}"),
        1 => format!("{{{out}"),
        _ => out,
    }
}

fn datetime(d: &mut Draw<'_>) -> String {
    let date = format!(
        "{}-{:02}-{:02}",
        d.pick(&["2026", "2024", "0001", "99999", "10000"]),
        d.int(0, 13),
        d.int(0, 32)
    );
    let time = format!(
        "{:02}:{:02}:{:02}",
        d.int(0, 25),
        d.int(0, 61),
        d.int(0, 61)
    );
    match d.int(0, 3) {
        0 => date,
        1 => time,
        2 => format!("{date}{}{time}", d.pick(&[" ", "T", "t"])),
        _ => format!(
            "{} {}",
            d.int(0, 30),
            d.pick(&["days", "hour", "mons", "y", "@"])
        ),
    }
}

const TOKENS: [&str; 18] = [
    "{",
    "}",
    "[",
    "]",
    ",",
    ":",
    "=",
    "1",
    "-2.5e3",
    "null",
    "true",
    "\"a\"",
    "\"\\ud800\"",
    "\"\\ud83d\\ude00\"",
    "\"\\x\"",
    "'a'",
    " ",
    "NaN",
];

fn tokens(d: &mut Draw<'_>) -> String {
    let inner = |d: &mut Draw<'_>| d.list(0, 5, |d| d.pick(&TOKENS)).concat();
    match d.int(0, 3) {
        0 => format!("{{{}}}", inner(d)),
        1 => format!("[{}]", inner(d)),
        2 => format!("{{\"a\": {}}}", d.pick(&TOKENS)),
        _ => inner(d),
    }
}

fn text(d: &mut Draw<'_>) -> String {
    let body = match d.int(0, 6) {
        0 | 1 => format!("{}{}", d.pick(&SIGNS), number(d)),
        2 => word(d),
        3 => uuid(d),
        5 | 6 => tokens(d),
        _ => datetime(d),
    };
    let mut body: Vec<char> = body.chars().collect();
    if d.int(0, 3) == 0 {
        let at = d.int(0, body.len());
        let mark: Vec<char> = d.pick(&MARKS).chars().collect();
        body.splice(at..at, mark);
    }
    let body: String = body.into_iter().collect();
    format!("{}{body}{}", d.pick(&SPACES), d.pick(&SPACES))
}

#[test]
fn a_verdict_is_stable_and_text_with_a_nul_is_never_rejected() {
    check(
        |d| {
            d.list(1, 8, |d| {
                d.list(0, 12, |d| {
                    let ascii = char::from(d.int(0, 127) as u8);
                    d.pick(&[ascii, ascii, 'é', '\0', '٣'])
                })
                .into_iter()
                .collect::<String>()
            })
        },
        |texts| {
            for text in &texts {
                for (sqlty, _, _) in TYPES {
                    let verdict = problem(sqlty, text);
                    prop_assert_eq!(&verdict, &problem(sqlty, text), "{} {:?}", sqlty, text);
                    prop_assert!(!text.contains('\0') || verdict.is_none(), "{sqlty}");
                }
            }
            Ok(())
        },
    );
}

static SERVER: LazyLock<Option<Mutex<postgres::Client>>> = LazyLock::new(|| {
    let dsn = std::env::var("SQLTY_PG_DSN").ok()?;
    let client =
        postgres::Client::connect(&dsn, postgres::NoTls).expect("connects to SQLTY_PG_DSN");
    Some(Mutex::new(client))
});

#[test]
fn rejected_text_is_what_postgres_rejects() {
    let Some(server) = SERVER.as_ref() else {
        return eprintln!(
            "rejected_text_is_what_postgres_rejects: set SQLTY_PG_DSN to compare with a server"
        );
    };
    check(
        |d| d.list(1, 16, text),
        |texts| {
            let mut client = server
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            let types: Vec<&str> = TYPES.iter().map(|(_, pg, _)| *pg).collect();
            let rows = client
                .query(
                    "SELECT t, ty, pg_input_is_valid(t, ty)
                     FROM unnest($1::text[]) t, unnest($2::text[]) ty",
                    &[&texts, &types],
                )
                .expect("pg_input_is_valid answers");
            for row in rows {
                let (text, pg, valid): (String, String, bool) =
                    (row.get(0), row.get(1), row.get(2));
                let (sqlty, _, exact) = TYPES
                    .iter()
                    .find(|(_, name, _)| *name == pg)
                    .expect("a type");
                let ours = problem(sqlty, &text).is_some();
                prop_assert!(
                    !(ours && valid),
                    "sqlty rejects {text:?} as {pg}, PostgreSQL takes it"
                );
                prop_assert!(
                    !(*exact && !ours && !valid),
                    "PostgreSQL rejects {text:?} as {pg}, sqlty takes it"
                );
            }
            Ok(())
        },
    );
}

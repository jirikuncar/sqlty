//! Text PostgreSQL rejects for a type, as `tests/test_driver_values.py` checks it against a
//! server: every rejected case here is one the server rejects too.

use sqlty_sql::pg_input::{problem, rejected};

fn accepts(cases: &[(&str, &[&str])]) {
    for (sql_type, texts) in cases {
        for text in *texts {
            assert_eq!(rejected(sql_type, text), None, "{sql_type} {text:?}");
        }
    }
}

fn rejects(cases: &[(&str, &str, &[&str])]) {
    for (sql_type, name, texts) in cases {
        for text in *texts {
            let found = rejected(sql_type, text);
            assert_eq!(found.as_deref(), Some(*name), "{sql_type} {text:?}");
        }
    }
}

#[test]
fn accepted() {
    let cases = [
        (
            "SMALLINT",
            &["1", " -32768 ", "+0x7FFF", "0o17", "0b1_01", "1_000"][..],
        ),
        ("INT", &["0x_1", "2147483647"]),
        ("BIGINT", &["-9223372036854775808"]),
        (
            "DECIMAL(10, 2)",
            &[
                "1_000.5",
                ".5",
                "5.",
                "1e3",
                "-1.5E-3",
                "NaN",
                "-inf",
                "+Infinity",
                "0x1F",
                "1e131071",
                "1e-16383",
                "0e1073741823",
            ],
        ),
        (
            "FLOAT",
            &[
                "1e3",
                "inf",
                "nan(123)",
                "0x1p3",
                "0x.8",
                "0xA.P-2",
                "3.4028235e38",
                "1e-45",
                "0e-999",
            ],
        ),
        (
            "DOUBLE",
            &["-.5", " 2 ", "2.5e-324", "1.7976931348623157e308"],
        ),
        (
            "BOOLEAN",
            &["t", "TRUE", " yes ", "of", "on", "n", "1", "0"],
        ),
        (
            "UUID",
            &[
                "a0eebc99-9c0b-4ef8-bb6d-6bb9bd380a11",
                "{A0EEBC999C0B4EF8BB6D6BB9BD380A11}",
                "a0ee-bc99-9c0b-4ef8-bb6d-6bb9-bd38-0a11",
            ],
        ),
        (
            "DATE",
            &[
                "2024-02-29",
                "2026-01-31",
                "today",
                "January 8, 99 BC",
                "0000-01-01",
                "2026-11-26 Japan",
                "20261204",
                "261204",
                "2026-12-04 10:00",
                "J2451187",
                "1999.008",
                "99.360",
                "2026.12.04",
                "12:30 today",
            ],
        ),
        (
            "TIME",
            &[
                "allballs",
                "23:59:60",
                "24:00:00.000",
                "12:30:00.123456",
                "1:30",
                "12:30:",
                "12:30.",
                "12:30.x",
                "12:30:00:00",
                "30:00.5",
            ],
        ),
        ("TIMETZ", &["now"]),
        (
            "TIMESTAMP",
            &[
                "2026-11-26T07:00:00.5",
                "2026-11-26 24:00",
                "epoch",
                "2026-11-26X",
                "2025-02-29 BC",
            ],
        ),
        (
            "TIMESTAMPTZ",
            &[
                "-infinity",
                "2026-11-26 07:00 UTC",
                "today utc",
                "today America/Port-au-Prince",
            ],
        ),
        (
            "INTERVAL",
            &["1 day 2 hours ago", "PT", ".", "infinity", "@ 1 minute"],
        ),
        ("TEXT", &["anything"]),
    ];
    accepts(&cases);
    assert_eq!(rejected("INT", "a\0"), None, "PostgreSQL text holds no NUL");
    assert_eq!(problem("JSON", "\0"), None, "PostgreSQL text holds no NUL");
}

#[test]
fn rejected_texts() {
    let cases = [
        (
            "SMALLINT",
            "smallint",
            &["", "abc", "32768", "_1", "1__0", "1_", "0x", "1.5", "--1"][..],
        ),
        ("INT", "integer", &["2147483648", "0xg"]),
        ("BIGINT", "bigint", &["9223372036854775808", "1e3"]),
        (
            "DECIMAL",
            "numeric",
            &[
                "1,50",
                ".",
                "1e",
                "e1",
                "0x1p3",
                "1.2.3",
                "10e131071",
                "0.5e-16383",
                "0e1073741824",
            ],
        ),
        (
            "FLOAT",
            "real",
            &[
                "1_0.5",
                "high",
                "0x",
                "0x1p",
                "nan(",
                "0b1",
                "abcé",
                "3.4028236e38",
                "-1e39",
                "0.7e-45",
            ],
        ),
        ("DOUBLE", "double precision", &["1,5", "1e309", "2.4e-324"]),
        ("BOOLEAN", "boolean", &["o", "", "nope", "2"]),
        (
            "UUID",
            "uuid",
            &[
                "a0eebc99",
                " a0eebc999c0b4ef8bb6d6bb9bd380a11",
                "{a0eebc999c0b4ef8bb6d6bb9bd380a11",
                "a0eebc99-9c0b-4ef8-bb6d-6bb9bd380a11-",
                "g0eebc999c0b4ef8bb6d6bb9bd380a11",
            ],
        ),
        (
            "DATE",
            "date",
            &[
                "",
                " ",
                "not a date",
                "Japan",
                "2026-02-29",
                "2026-13-01",
                "2026-04-31",
                "yesterday-ish",
                "today-utc",
                "today.",
                "infinity/",
                "12:30",
                "12:30:00.5",
                "1.5",
                "1999.08",
                "12",
                "2026",
            ],
        ),
        (
            "TIME",
            "time",
            &["25:00", "12:60", "23:59:61", "24:00:01", "24:00:00.5"],
        ),
        ("TIMETZ", "time with time zone", &["z"]),
        (
            "TIMESTAMP",
            "timestamp",
            &["2026-11-26 25:00", "2026-02-30T00:00", "2026-02-30"],
        ),
        ("TIMESTAMPTZ", "timestamp with time zone", &["forever"]),
        ("INTERVAL", "interval", &["", "forever", "ago"]),
    ];
    rejects(&cases);
}

#[test]
fn accepted_containers() {
    accepts(&[
        ("JSON", &["null", "{\"a\": [1]}"][..]),
        (
            "VARBINARY",
            &["", "\\x", "\\xab cd ", "a\\\\b", "a\\101", "é"],
        ),
        ("BIT(3)", &["", "101", "b11", "B", "xF"]),
        ("VARBIT", &["XfF"]),
        (
            "INT4RANGE",
            &[
                "empty",
                " EMPTY ",
                "[1,5)",
                "(1,1)",
                "(,)",
                "[1,]",
                "[\"1\",\\2]",
                "[1,2) ",
            ],
        ),
        ("INT8RANGE", &["[2147483648,]"]),
        ("NUMRANGE", &["[1.5,2]", "[0x10,20]"]),
        (
            "DATERANGE",
            &["[2025-01-01,2025-02-01)", "[2025-01-01,today]"],
        ),
        ("TSRANGE", &["[\"2025-01-01 10:00\",]"]),
        ("TSTZRANGE", &["(,2025-01-01]"]),
        (
            "ARRAY<INT>",
            &[
                "{}",
                " { } ",
                "{ 1 , 2 }",
                "{null,1}",
                "{\"1\",2}",
                "[1:2]={1,2}",
                "{{1},{2}}",
                "{\\1}",
            ],
        ),
        ("ARRAY<TEXT>", &["{\"\"}", "{\"a}\\\"\"}", "{a b,c}"]),
        ("ARRAY<HSTORE>", &["{a}"]),
    ]);
}

#[test]
fn rejected_containers() {
    rejects(&[
        ("JSONB", "jsonb", &["", "{a}", "[1,]"][..]),
        (
            "VARBINARY",
            "bytea",
            &["\\xzz", "\\xabc", "\\xa b", "\\Xab", "a\\b", "a\\401"],
        ),
        ("BIT(3)", "bit", &["102", "xFg", " 1"]),
        ("VARBIT", "bit varying", &["2"]),
        (
            "INT4RANGE",
            "int4range",
            &[
                "",
                "junk",
                "[5,1]",
                "[1,5",
                "[1]",
                "[1,2,3]",
                "[1,2]x",
                "[a,2]",
                "[\"1,2]",
                "[2147483648,]",
                "[1,\\",
            ],
        ),
        ("NUMRANGE", "numrange", &["[2.5,1]"]),
        (
            "DATERANGE",
            "daterange",
            &["[2025-02-01,2025-01-01)", "[2025-13-01,)"],
        ),
        (
            "ARRAY<INT>",
            "integer[]",
            &[
                "", "1,2", "}", "{1", "{1,}", "{,}", "{1}}", "{1}x", "{1 2}", "{1\"2\"}",
                "{\"1\"2}", "{\"1", "{\\", "[1:2]1", "[1:2]", "{\"\"}", "{1{2}}",
            ],
        ),
        ("ARRAY<HSTORE>", "hstore[]", &["{a,b"]),
    ]);
}

#[test]
fn json_documents() {
    let deep = format!("{}{}", "[".repeat(5000), "]".repeat(5000));
    let long = "9".repeat(5000);
    for text in [
        &long,
        "null",
        " {\"a\": [1, -2.5e3, \"\\u00e9\"]}\n",
        "\"text\"",
        "1e400",
        &deep,
    ] {
        assert_eq!(problem("JSONB", text), None, "{text}");
        assert_eq!(problem("JSON", text), None, "{text}");
    }
    for text in [
        "\"\\ud800\"",
        "\"\\ud800\\n\"",
        "\"\\ud800x\"",
        "\"\\udc00\"",
    ] {
        assert_eq!(problem("JSON", text), None, "{text}");
        assert!(problem("JSONB", text).is_some(), "{text}");
    }
    for text in [
        "",
        "{not json",
        "{'a': 1}",
        "{\"a\": 1,}",
        "{\"a\": NaN}",
        "Infinity",
        "01",
        "1 2",
        "\"a\tb\"",
        "\"\\x\"",
    ] {
        for sql_type in ["JSON", "JSONB"] {
            assert_eq!(
                problem(sql_type, text).as_deref(),
                Some("not valid JSON"),
                "{text}"
            );
        }
    }
}

#[test]
fn array_literals() {
    for text in [
        "{}",
        " {1,2}",
        "{\"a=b\"}",
        "[0:1]={1,2}",
        "[0:1] = {1,2}",
        "[1:1][0:1]={{1,2}}",
    ] {
        assert_eq!(problem("ARRAY<INT>", text), None, "{text}");
    }
    for text in ["", "1,2", "[1,2]", "[\"a={b}\"]", "(1)"] {
        assert_eq!(
            problem("ARRAY<TEXT>", text).as_deref(),
            Some("no array literal"),
            "{text}"
        );
    }
}

#[test]
fn text_of_another_type() {
    assert_eq!(problem("INT", "1"), None);
    assert_eq!(
        problem("INT", "one").as_deref(),
        Some("not valid input for integer")
    );
}

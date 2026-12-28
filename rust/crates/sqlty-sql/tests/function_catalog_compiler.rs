//! The function catalog compiler of `build.rs`: what it accepts, and the line each error
//! names.

#![expect(clippy::expect_used, reason = "a failed setup fails the test")]

#[path = "../functions/compile.rs"]
#[allow(dead_code, unreachable_pub, clippy::unwrap_used)]
mod functions;

use functions::{casts, compile, volatility};

fn error(line: &str) -> String {
    compile("t.txt", "T", &format!("# docs: https://x/\n{line}\n"))
        .expect_err("the catalog must not compile")
}

#[test]
fn parameters_options_and_repeats() {
    let code = compile(
        "t.txt",
        "T",
        "# A comment.\n# docs: https://x/\n\nb(VARIADIC \"any\") -> int\tb.html\t3.38\na(s: text[], [n: int[, m: int]], ...) -> setof record(k text)\ta.html\n",
    )
    .expect("the catalog compiles");
    assert!(code.starts_with("pub(crate) static T: Catalog"));
    let a = code.find("name: \"a\"").expect("a");
    assert!(a < code.find("name: \"b\"").expect("b"), "sorted by name");
    assert!(code.contains(
        "returns: \"setof record(k text)\", dialect: SqlDialect::Other(\"t\"), page: \"a.html\", since: &[], required: 1, variadic: true, parameters: &[\
         Parameter { name: Some(\"s\"), label: (2, 11), optional: false }, \
         Parameter { name: Some(\"n\"), label: (14, 20), optional: true }, \
         Parameter { name: Some(\"m\"), label: (23, 29), optional: true }, ]"
    ), "{code}");
    assert!(code.contains(
        "page: \"b.html\", since: &[3, 38], required: 1, variadic: true, parameters: &[Parameter { name: None, label: (11, 16), optional: false }, ]"
    ), "{code}");
}

#[test]
fn types_hold_parentheses_and_brackets() {
    let code = compile(
        "t.txt",
        "T",
        "# docs: https://x/\nc(m: MAP(K, V), a: FLOAT[3][, b: STRUCT(x INT[])]) -> K\tc.html\n",
    )
    .expect("the catalog compiles");
    assert!(
        code.contains(
            "required: 2, variadic: false, parameters: &[\
         Parameter { name: Some(\"m\"), label: (2, 14), optional: false }, \
         Parameter { name: Some(\"a\"), label: (16, 27), optional: false }, \
         Parameter { name: Some(\"b\"), label: (30, 48), optional: true }, ]"
        ),
        "{code}"
    );
}

#[test]
fn a_result_is_optional() {
    let code = compile("t.txt", "T", "# docs: https://x/\nabs(X)\tabs.html\n")
        .expect("the catalog compiles");
    assert!(
        code.contains("label: \"abs(X)\", returns: \"\", "),
        "{code}"
    );
}

#[test]
#[rustfmt::skip]
fn errors_name_the_line() {
    assert_eq!(
        compile("t.txt", "T", "a() -> int\tp\n").expect_err("no docs"),
        "t.txt: no `# docs:` line"
    );
    for (line, message) in [
        ("a() -> int", "no tab before the page"),
        ("a(é) -> int\tp", "a signature must be ASCII"),
        ("a -> int\tp", "no `(`"),
        ("A() -> int\tp", "`A` is not a lower-case function name"),
        ("(x) -> int\tp", "`` is not a lower-case function name"),
        ("a(x\tp", "no `)` at the end or before ` -> `"),
        ("a(x]) -> int\tp", "unbalanced `]`"),
        ("a([x) -> int\tp", "unbalanced `[` or `(`"),
        ("a(x), b) -> int\tp", "unbalanced `)`"),
        ("a(...) -> int\tp", "`...` repeats no parameter"),
        ("a() -> int\tp\tx", "the release after the page is not a version"),
    ] {
        assert_eq!(error(line), format!("t.txt:2: {message}"), "{line}");
    }
}

#[test]
fn volatility_by_name_and_argument_count() {
    let code = volatility("v.txt", "# A comment.\n\nabs\nrandom\t*\nts_rewrite\t2\n")
        .expect("the volatility list compiles");
    assert_eq!(
        code,
        "static BUILTINS: &[(&str, Volatile)] = &[\n    (\"abs\", Volatile::Never),\n    (\"random\", Volatile::Always),\n    (\"ts_rewrite\", Volatile::Arities(&[2])),\n];\n"
    );
    assert_eq!(
        volatility("v.txt", "b\na\n").expect_err("unsorted"),
        "v.txt:2: `a` is not sorted"
    );
}

#[test]
fn casts_by_source_type() {
    let code = casts("c.txt", "# A comment.\n\nbool\ttext\tint4\ncid\t-\t-\n")
        .expect("the cast list compiles");
    assert_eq!(
        code,
        "static BUILTINS: &[Builtin] = &[\n    Builtin { name: \"bool\", automatic: &[\"text\"], explicit: &[\"int4\"] },\n    Builtin { name: \"cid\", automatic: &[], explicit: &[] },\n];\n"
    );
    for (text, message) in [
        ("b\t-\t-\na\t-\t-\n", "c.txt:2: `a` is not sorted"),
        ("a\n", "c.txt:1: not three fields"),
    ] {
        assert_eq!(casts("c.txt", text).expect_err("rejected"), message);
    }
}

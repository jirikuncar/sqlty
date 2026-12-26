//! The pattern compiler of `build.rs`: what it accepts, and what each error names.

#[path = "../patterns/compile.rs"]
mod patterns;

use patterns::compile;

fn compile_one(rule: &str, text: &str) -> Result<String, String> {
    compile(&[(format!("patterns/{rule}.toml"), text.to_string())])
}

fn pattern(keys: &str) -> String {
    format!("[[pattern]]\n{keys}\n")
}

#[test]
fn a_pattern_is_found_by_its_first_word_and_a_column_by_its_type() {
    let drop = pattern("match = \"DROP TABLE __name\"\nmessage = \"drops {name}\"");
    let code = compile_one("drop-schema-or-database", &drop).expect("a valid pattern");
    assert!(
        code.contains(r#"(Subject::Statement, "drop") => &[0]"#),
        "{code}"
    );
    assert!(
        code.contains(r#"&[Piece::Text("drops "), Piece::Value("name")]"#),
        "{code}"
    );
    let columns = pattern(
        "match = \"column __name money\"
message = \"\"",
    ) + &pattern(
        "match = \"column __name __type\"
where.type = [\"JSON\"]
message = \"{TYPE}\"",
    );
    let code = compile_one("prefer-text", &columns).expect("a valid pattern");
    assert!(
        code.contains(r#"(Subject::Column, "json") => &[1]"#),
        "{code}"
    );
    assert!(
        code.contains(r#"(Subject::Column, "money") => &[0]"#),
        "{code}"
    );
    assert!(code.contains(r#"Piece::Capitals("type")"#), "{code}");
}

#[test]
fn a_function_is_found_by_its_name_and_rest_takes_the_closing_parenthesis() {
    let text =
        pattern("match = \"function f(__a, __rest)\"\nlacks = [\", TRUE)\"]\nmessage = \"\"");
    let code = compile_one("set-role", &text).expect("a valid pattern");
    assert!(
        code.contains(r#"(Subject::Function, "f") => &[0]"#),
        "{code}"
    );
    assert!(
        code.contains(r#"[Part::Word(","), Part::Word("true"), Part::Word(")")]"#),
        "{code}"
    );
}

#[test]
fn each_error_names_the_file_the_pattern_and_what_is_wrong() {
    #[rustfmt::skip]
    let cases = [
        ("no-such-rule", "match = \"DROP __x\"\nmessage = \"\"", "no rule page has this name"),
        ("prefer-text", "match = \"DROP __x\"\nmessage = \"\"\nwhen = 1", "unknown field `when`"),
        ("prefer-text", "match = \"__x DROP\"\nmessage = \"\"", "`__x DROP`: a pattern starts with a word"),
        ("prefer-text", "match = \"DROP __rest TABLE\"\nmessage = \"\"", "`__rest` comes last"),
        ("prefer-text", "match = \"DROP __x\"\ncontains = [\"A\"]\nmessage = \"\"", "`contains` and `lacks` search `__rest`"),
        ("prefer-text", "match = \"DROP __rest\"\nlacks = [\"__x A\"]\nmessage = \"\"", "start with a word"),
        ("prefer-text", "match = \"DROP __rest\"\ncontains = [\"A __rest\"]\nmessage = \"\"", "have no `__rest`"),
        ("prefer-text", "match = \"DROP __x\"\nwhere.y = [\"A\"]\nmessage = \"\"", "`match` has no `__y`"),
        ("prefer-text", "match = \"DROP __x\"\nexcept.y = [\"A\"]\nmessage = \"\"", "`match` has no `__y`"),
        ("prefer-text", "match = \"DROP __x\"\nwhere.x = \"identity\"\nmessage = \"\"", "unknown condition `identity` of `__x`"),
        ("prefer-text", "match = \"column __name varchar(__n)\"\nwhere.n = \"primary-key\"\nmessage = \"\"", "unknown condition `primary-key` of `__n`"),
        ("prefer-text", "match = \"GRANT __x\"\nwhere.x = \"always-true\"\nmessage = \"\"", "unknown condition `always-true` of `__x`"),
        ("prefer-text", "match = \"DROP __x\"\nwhere.x = []\nmessage = \"\"", "`where.x` lists no value"),
        ("prefer-text", "match = \"DROP __x\"\nwhere.x = [\"A\"]\nexcept.x = [\"B\"]\nmessage = \"\"", "`where.x` already lists"),
        ("prefer-text", "match = \"DROP __x\"\nmessage = \"{y}\"", "nothing binds `{y}`"),
        ("prefer-text", "match = \"DROP __x\"\nmessage = \"{type}\"", "nothing binds `{type}`"),
        ("prefer-text", "match = \"DROP __rest\"\nmessage = \"{found}\"", "nothing binds `{found}`"),
        ("prefer-text", "match = \"DROP __x\"\nmessage = \"{x\"", "a `{` without a `}`"),
        ("prefer-text", "match = \"column __x money\"\nmessage = \"\"\nfix.type = \"TEXT\"", "the rule's page is not `fixable`"),
        ("prefer-identity", "match = \"DROP __x\"\nmessage = \"\"\nfix.type = \"TEXT\"", "only a column has a type to fix"),
        ("prefer-text", "match = \"column __x __type\"\nmessage = \"\"", "a column pattern names its types"),
        ("set-role", "match = \"function __f(__rest)\"\nmessage = \"\"", "a function pattern its names"),
        ("prefer-text", "match = \"column __x money\"\nmessage = \"{statement}\"", "nothing binds `{statement}`"),
        ("prefer-text", "match = \"column __x\"\nmessage = \"\"", "a column pattern names its types"),
    ];
    for (rule, keys, expected) in cases {
        let error = compile_one(rule, &pattern(keys)).expect_err(keys);
        assert!(
            error.starts_with(&format!("patterns/{rule}.toml: ")),
            "{error}"
        );
        assert!(error.contains(expected), "{keys}\n{error}");
    }
}

#[test]
fn a_pattern_an_earlier_one_always_precedes_is_an_error() {
    #[rustfmt::skip]
    let cases = [
        ("match = \"DROP __x\"", "match = \"DROP __y\"", true),
        ("match = \"DROP __rest\"", "match = \"DROP TABLE __y\"", true),
        ("match = \"DROP TABLE __y\"", "match = \"DROP __rest\"", false),
        ("match = \"GRANT ALL ON __o TO __r\"", "match = \"GRANT ALL ON TABLE __o TO __r\"", true),
        ("match = \"GRANT ALL ON TABLE __o TO __r\"", "match = \"GRANT ALL ON __o TO __r\"", false),
        ("match = \"column __n money\"", "match = \"column __n money(__p)\"", true),
        ("match = \"column __n money(__p)\"", "match = \"column __n money\"", false),
        ("match = \"DROP __x\"\nwhere.x = [\"A\", \"B\"]", "match = \"DROP __x\"\nwhere.x = [\"B\"]", true),
        ("match = \"DROP __x\"\nwhere.x = [\"B\"]", "match = \"DROP __x\"\nwhere.x = [\"A\", \"B\"]", false),
        ("match = \"DROP __x\"\nexcept.x = [\"A\"]", "match = \"DROP A\"", false),
        ("match = \"DROP __x\"\nexcept.x = [\"A\"]", "match = \"DROP B\"", true),
        ("match = \"DROP __x\"\nexcept.x = [\"A\"]", "match = \"DROP __x\"", false),
        ("match = \"DROP __rest\"\ncontains = [\"A\", \"B\"]", "match = \"DROP __rest\"\ncontains = [\"B\"]", true),
        ("match = \"DROP __rest\"\ncontains = [\"A\"]", "match = \"DROP __rest\"", false),
        ("match = \"DROP __rest\"\nlacks = [\"A\"]", "match = \"DROP __rest\"", false),
        ("match = \"DROP __rest\"\nlacks = [\"A\"]", "match = \"DROP __rest\"\nlacks = [\"A\", \"B\"]", true),
        ("match = \"DROP __rest\"\nlacks = [\"A\"]", "match = \"DROP __a __rest\"\nlacks = [\"A\"]", false),
        ("match = \"DROP __x\"\nexcept.x = [\"A\"]", "match = \"DROP __x\"\nwhere.x = [\"B\"]", true),
        ("match = \"DROP __rest\"\ncontains = [\"A\"]", "match = \"DROP __rest\"\ncontains = [\"A B\"]", true),
        ("match = \"DROP __rest\"\nlacks = [\"A B\"]", "match = \"DROP __rest\"\nlacks = [\"A\"]", true),
        ("match = \"DROP __rest\"\nlacks = [\"A\"]", "match = \"DROP __rest\"\nlacks = [\"A B\"]", false),
        ("match = \"DROP __x TO\"", "match = \"DROP __y TO __z TO\"", false),
        ("match = \"DROP __a __b\"", "match = \"DROP __c TO\"", false),
        ("match = \"CHECK (__expr)\"\nwhere.expr = \"always-true\"", "match = \"CHECK (__expr)\"", false),
        ("match = \"CHECK (__expr)\"", "match = \"CHECK (__expr)\"\nwhere.expr = \"always-true\"", true),
    ];
    for (first, second, expected) in cases {
        let entry = |keys: &str| pattern(&format!("{keys}\nmessage = \"\""));
        let outcome = compile_one("prefer-text", &(entry(first) + &entry(second)));
        assert_eq!(outcome.is_err(), expected, "{first}\n{second}\n{outcome:?}");
    }
}

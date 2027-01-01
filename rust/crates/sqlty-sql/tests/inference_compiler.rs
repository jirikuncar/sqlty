//! The inference rule compiler of `build.rs`: what it accepts, and the rule and file each
//! error names.

#![expect(clippy::expect_used, reason = "a failed setup fails the test")]

#[path = "../rules/compile.rs"]
#[allow(dead_code, unreachable_pub, clippy::unwrap_used)]
mod inference;

use inference::compile;

const VALID: &str = r#"
[[rule]]
id = "test.long-arrow"
signatures = ["LongArrow(@json, _) -> TEXT"]
nullability = "nullable"
reference.postgres = "PostgreSQL 17 documentation, Table 9.45"
versions.postgres = ">=14"
docs.postgres = "functions-json.html#FUNCTIONS-JSON-OP-TABLE"
reasoning = "Text out."
"#;

fn compile_one(path: &str, text: &str) -> Result<String, String> {
    compile(&[(path.to_string(), text.to_string())])
}

fn error(path: &str, text: &str) -> String {
    compile_one(path, text).expect_err("the rules must not compile")
}

fn predicates<'a>(code: &'a str, field: &str) -> Vec<&'a str> {
    code.split(&format!("{field}: Some(0x"))
        .skip(1)
        .filter_map(|rest| rest.split_once(" /* ")?.1.split_once(" */)"))
        .map(|(types, _)| types)
        .collect()
}

#[test]
fn a_rule_becomes_data_and_a_match_arm() {
    let code = compile_one("rules/common/a.inference.toml", VALID).unwrap();
    assert!(code.contains(r#"id: "test.long-arrow""#));
    assert!(code.contains("LongArrow(JSON | JSONB, _)\n"));
    assert!(code.contains(
        "BinaryOperator::LongArrow => Some(&Symbol { reads_left: true, reads_right: false,"
    ));
}

#[test]
fn a_rule_keeps_the_versions_and_page_it_cites() {
    let code = compile_one("rules/common/a.inference.toml", VALID).unwrap();
    assert!(code.contains(
        r#"docs: "functions-json.html#FUNCTIONS-JSON-OP-TABLE", since: release(&[14]), before: u32::MAX"#
    ));
    let bounded = VALID.replace("\">=14\"", "\">=14,<18.1\"");
    let code = compile_one("rules/common/a.inference.toml", &bounded).unwrap();
    assert!(code.contains("since: release(&[14]), before: release(&[18, 1])"));
}

#[test]
fn no_rules_compile_to_an_empty_table() {
    let code = compile(&[]).unwrap();
    assert!(code.contains("pub(crate) static BINARY_RULES: &[BinaryRule] = &[\n];"));
}

#[test]
fn custom_operators_match_their_text() {
    let rule = VALID.replace("LongArrow", "Custom:<<=");
    let code = compile_one("rules/common/a.inference.toml", &rule).unwrap();
    assert!(code.contains(r#""<<=" => Some(&Symbol {"#));
}

#[test]
fn prefix_operators_get_their_own_match() {
    let rule = VALID
        .replace("LongArrow(@json, _)", "Prefix:DoubleAt(@json)")
        .replace("nullability = \"nullable\"\n", "");
    let code = compile_one("rules/common/a.inference.toml", &rule).unwrap();
    assert!(code.contains(
        "UnaryOperator::DoubleAt => Some(&Symbol { reads_left: false, reads_right: true,"
    ));
    assert!(!code.contains("BinaryOperator::DoubleAt"));
}

#[test]
fn prefix_operators_have_one_operand_and_its_nullability() {
    let prefix = VALID.replace("LongArrow", "Prefix:DoubleAt");
    let message = error("rules/common/a.inference.toml", &prefix);
    assert!(
        message.ends_with("a prefix operator has one operand"),
        "{message}"
    );
    let nullable = prefix.replace("(@json, _)", "(@json)");
    let message = error("rules/common/a.inference.toml", &nullable);
    assert!(message.contains("drop `nullability`"), "{message}");
    let common = nullable
        .replace("nullability = \"nullable\"\n", "")
        .replace("-> TEXT", "-> @common");
    let message = error("rules/common/a.inference.toml", &common);
    assert!(message.ends_with("a SQL type or `@right`"), "{message}");
}

#[test]
fn malformed_toml_names_the_file() {
    let message = error("rules/common/bad.inference.toml", "[[rule]\nid = ");
    assert!(
        message.starts_with("rules/common/bad.inference.toml: "),
        "{message}"
    );
}

#[test]
fn unknown_fields_are_errors() {
    let message = error(
        "rules/common/a.inference.toml",
        &VALID.replace("signatures =", "typo = 1\nsignatures ="),
    );
    assert!(message.contains("unknown field `typo`"), "{message}");
}

#[test]
fn errors_name_the_rule_and_file() {
    let cases = [
        (
            VALID.replace("@json", "JSONZ"),
            "unknown operand type \"JSONZ\"",
        ),
        (
            VALID.replace("-> TEXT", "-> STRING"),
            "unknown result type \"STRING\"",
        ),
        (
            VALID.replace(r#""nullable""#, r#""maybe""#),
            "unknown nullability \"maybe\"",
        ),
        (
            VALID.replace("LongArrow", "long-arrow"),
            "\"long-arrow\" is neither an upper-case function",
        ),
        (
            VALID.replace("Text out.", ""),
            "`reference` and `reasoning` must not be empty",
        ),
        (
            VALID.replace("reference.postgres", "reference.oracle"),
            "`reference.oracle`: cite one of postgres, mysql, mariadb, cockroachdb, sqlite",
        ),
        (
            VALID.replace("versions.postgres = \">=14\"\n", ""),
            "`reference.postgres` needs `versions.postgres` and `docs.postgres`",
        ),
        (
            VALID.replace("docs.postgres", "docs.mysql"),
            "`reference.postgres` needs `versions.postgres` and `docs.postgres`",
        ),
        (
            VALID.replace("\nreasoning", "\nversions.mysql = \">=8.0\"\nreasoning"),
            "`mysql` has versions or docs but no `reference.mysql`",
        ),
        (
            VALID.replace("\">=14\"", "\"14\""),
            "`versions.postgres` \"14\" is not `>=X` or `>=X,<Y`",
        ),
        (
            VALID.replace("\">=14\"", "\">=17,<16\""),
            "`versions.postgres` \">=17,<16\" is not `>=X` or `>=X,<Y`",
        ),
        (
            VALID.replace("\">=14\"", "\">=a\""),
            "`versions.postgres` \">=a\" is not `>=X` or `>=X,<Y`",
        ),
        (
            VALID.replace("functions-json.html", "http://example.com/"),
            "is not a page of the documentation or an https URL",
        ),
        (
            VALID.replace("functions-json.html", "functions json.html"),
            "is not a page of the documentation or an https URL",
        ),
        (
            VALID.replace("signatures =", "dialects = [\"postgres\"]\nsignatures ="),
            "a rule in `common/` applies to every dialect",
        ),
    ];
    for (text, expected) in cases {
        let message = error("rules/common/a.inference.toml", &text);
        assert!(
            message.starts_with("rule test.long-arrow (rules/common/a.inference.toml): "),
            "{message}"
        );
        assert!(message.contains(expected), "{message}");
    }
}

#[test]
fn dialect_rules_name_known_dialects() {
    let rule = VALID.replace("signatures =", "dialects = [\"postgress\"]\nsignatures =");
    let message = error("rules/postgres/a.inference.toml", &rule);
    assert!(
        message.contains("unknown dialect \"postgress\""),
        "{message}"
    );
    let message = error("rules/postgres/a.inference.toml", VALID);
    assert!(message.contains("must name its `dialects`"), "{message}");
}

#[test]
fn duplicate_ids_are_errors() {
    let files = [
        (
            "rules/common/a.inference.toml".to_string(),
            VALID.to_string(),
        ),
        (
            "rules/common/b.inference.toml".to_string(),
            VALID.replace("LongArrow", "HashLongArrow"),
        ),
    ];
    let message = compile(&files).unwrap_err();
    assert!(
        message.contains("duplicate id, also in rules/common/a.inference.toml"),
        "{message}"
    );
}

#[test]
fn a_later_rule_an_earlier_one_covers_is_an_error() {
    let general = VALID.replace("(@json, _)", "(_, _)");
    let specific = VALID.replace("test.long-arrow", "test.specific");
    let ok = format!(
        "{specific}\n{}",
        general.replace("test.long-arrow", "test.general")
    );
    assert!(compile_one("rules/common/a.inference.toml", &ok).is_ok());
    let shadowed = format!("{general}\n{specific}");
    let message = error("rules/common/a.inference.toml", &shadowed);
    assert!(
        message.contains("rule test.specific (rules/common/a.inference.toml) never applies to LongArrow: rule test.long-arrow"),
        "{message}"
    );
}

#[test]
fn a_partial_overlap_with_another_result_is_an_error_unless_shadowed() {
    let json = VALID.replace("test.long-arrow", "test.left");
    let right = VALID
        .replace("test.long-arrow", "test.right")
        .replace("(@json, _) -> TEXT", "(_, @text) -> JSONB");
    let message = error("rules/common/a.inference.toml", &format!("{json}\n{right}"));
    assert!(
        message.contains("rule test.right (rules/common/a.inference.toml) overlaps rule test.left"),
        "{message}"
    );
    let shadowing = json.replace("signatures =", "shadows = [\"test.right\"]\nsignatures =");
    assert!(compile_one(
        "rules/common/a.inference.toml",
        &format!("{shadowing}\n{right}")
    )
    .is_ok());
    let unknown = json.replace("signatures =", "shadows = [\"test.nope\"]\nsignatures =");
    let message = error("rules/common/a.inference.toml", &unknown);
    assert!(
        message.contains("`shadows` names unknown rule test.nope"),
        "{message}"
    );
}

#[test]
fn one_rule_can_have_several_signatures() {
    let rule = VALID.replace(
        "[\"LongArrow(@json, _) -> TEXT\"]",
        "[\"LongArrow(JSON, _) -> TEXT\", \"\"\"LongArrow(JSONB,\n  _) -> JSONB\"\"\"]",
    );
    let code = compile_one("rules/common/a.inference.toml", &rule).unwrap();
    assert_eq!(code.matches(r#"id: "test.long-arrow""#).count(), 2);
    assert!(code.contains(r#"result: RuleType::Sql("JSONB")"#));
    let none = VALID.replace("[\"LongArrow(@json, _) -> TEXT\"]", "[]");
    let message = error("rules/common/a.inference.toml", &none);
    assert!(message.contains("`signatures` is empty"), "{message}");
}

#[test]
fn an_infix_operator_has_two_operands_that_do_not_repeat() {
    for (operands, expected) in [
        ("(@json)", "an infix operator has two operands"),
        ("(@json, _...)", "an operand of an operator does not repeat"),
        ("(@json{3})", "an infix operator has two operands"),
        ("(@json, _{2})", "an operand of an operator does not repeat"),
        (
            "(any @json, _)",
            "an operand of an operator does not repeat",
        ),
    ] {
        let message = error(
            "rules/common/a.inference.toml",
            &VALID.replace("(@json, _)", operands),
        );
        assert!(message.contains(expected), "{message}");
    }
}

#[test]
fn one_rule_can_cover_several_operators() {
    let rule = VALID.replace("LongArrow", "LongArrow | HashLongArrow");
    let code = compile_one("rules/common/a.inference.toml", &rule).unwrap();
    assert!(code.contains("BinaryOperator::HashLongArrow => Some(&Symbol {"));
    assert!(code.contains("BinaryOperator::LongArrow => Some(&Symbol {"));
}

#[test]
fn a_rule_of_later_versions_leaves_its_operands_to_the_next_rule() {
    let ungated = |rule: &str| rule.replace("\">=14\"", "\">=0\"");
    let postgres = |id: &str| {
        VALID
            .replace("test.long-arrow", id)
            .replace("signatures =", "dialects = [\"postgres\"]\nsignatures =")
    };
    let general = ungated(VALID).replace("(@json, _)", "(_, _)");
    let chains = |first: &str| {
        let code = compile(&[
            (
                "rules/postgres/a.inference.toml".to_string(),
                first.to_string(),
            ),
            ("rules/common/a.inference.toml".to_string(), general.clone()),
        ])
        .unwrap();
        let chains = code.split_once("static CHAINS: &[u16] = &").unwrap().1;
        chains.split_once(';').unwrap().0.to_string()
    };
    assert!(chains(&postgres("test.later")).contains("0, 1, 65535"));
    assert!(!chains(&ungated(&postgres("test.always"))).contains("0, 1,"));
}

#[test]
fn rules_of_different_dialects_do_not_overlap() {
    let sqlite = VALID.replace("signatures =", "dialects = [\"sqlite\"]\nsignatures =");
    let mysql = sqlite
        .replace("sqlite", "mysql")
        .replace("test.long-arrow", "test.mysql");
    let text = format!("{sqlite}\n{mysql}");
    assert!(compile_one("rules/dialects/a.inference.toml", &text).is_ok());
}

#[test]
fn a_dialect_rule_repeating_a_common_one_is_an_error() {
    let sqlite = VALID
        .replace("signatures =", "dialects = [\"sqlite\"]\nsignatures =")
        .replace("test.long-arrow", "test.sqlite");
    let files = [
        (
            "rules/common/a.inference.toml".to_string(),
            VALID.to_string(),
        ),
        ("rules/sqlite/a.inference.toml".to_string(), sqlite.clone()),
    ];
    let message = compile(&files).unwrap_err();
    assert!(
        message.contains(
            "rule test.sqlite (rules/sqlite/a.inference.toml) repeats rule test.long-arrow"
        ),
        "{message}"
    );
    let other = sqlite.replace("-> TEXT", "-> JSON");
    let files = [
        (
            "rules/common/a.inference.toml".to_string(),
            VALID.to_string(),
        ),
        ("rules/sqlite/a.inference.toml".to_string(), other),
    ];
    assert!(compile(&files).is_ok());
}

const FUNCTION: &str = r#"
[[rule]]
id = "test.sum"
signatures = ["SUM(@integer, _...) -> BIGINT"]
nullability = "aggregate"
reference.postgres = "PostgreSQL 17 documentation, Table 9.60"
versions.postgres = ">=14"
docs.postgres = "functions-aggregate.html#FUNCTIONS-AGGREGATE-TABLE"
reasoning = "Wider."
"#;

#[test]
fn function_rules_become_their_own_table() {
    let code = compile_one("rules/common/a.inference.toml", FUNCTION).unwrap();
    assert!(code.contains("pub(crate) static FUNCTION_RULES: &[FunctionRule] = &["));
    assert!(code.contains(r#"("SUM", 0, 1),"#));
    assert!(code.contains("result: FunctionType::Sql(\"BIGINT\")"));
    assert!(code.contains("nullability: FunctionNullability::Aggregate"));
    let known = FUNCTION.replace(
        "(@integer, _...) -> BIGINT",
        "(@known, _...) -> @argument-as TEXT",
    );
    let code = compile_one("rules/common/a.inference.toml", &known).unwrap();
    assert!(code.contains("argument: Some(0x80000000000000000000000000000000 /* @known */)"));
    assert!(code.contains(r#"result: FunctionType::ArgumentAs("TEXT")"#));
}

#[test]
fn function_rules_read_the_first_two_arguments() {
    let second = FUNCTION.replace(
        "(@integer, _...) -> BIGINT",
        "(_, JSON, _...) -> @argument(1)",
    );
    let code = compile_one("rules/common/a.inference.toml", &second).unwrap();
    assert!(code.contains("argument: None,\n        second: Some(0x"));
    assert_eq!(predicates(&code, "second"), ["JSON"]);
    assert!(code.contains("result: FunctionType::Argument(1)"));
    let cases = [
        ("()", "a function signature ends with `...`"),
        ("(@integer)", "a function signature ends with `...`"),
        ("(@integer...)", "only an `any` operand repeats its types"),
        ("(any @integer, _...)", "`any` is for the repeated operand"),
        (
            "(any _...)",
            "`any` gives types to arguments no other operand does",
        ),
        (
            "(@integer, any @text...)",
            "`any` gives types to arguments no other operand does",
        ),
        ("(any @integer{0})", "a function signature ends with `...`"),
        ("(_: STRING, _...)", "unknown parameter type"),
        (
            "(_, _, @integer, _...)",
            "reads the first two arguments only",
        ),
        (
            "(_: TEXT, any @text...)",
            "a signature with `any` gives no parameter types",
        ),
        ("(_..., _)", "only the last operand repeats"),
        (
            "(any @integer{x})",
            "is not `Name(types: parameter, ...) -> type`",
        ),
        ("(, _...)", "is not `Name(types: parameter, ...) -> type`"),
        ("[_]", "is not `Name(types: parameter, ...) -> type`"),
    ];
    for (operands, expected) in cases {
        let text = FUNCTION.replace("(@integer, _...)", operands);
        let message = error("rules/common/a.inference.toml", &text);
        assert!(message.contains(expected), "{message}");
    }
}

#[test]
fn a_function_signature_gives_parameter_types() {
    let text = FUNCTION.replace("(@integer, _...)", "(@integer, _: TEXT, _, _: @common...)");
    let code = compile_one("rules/common/a.inference.toml", &text).unwrap();
    assert!(
        code.contains(r#"parameters: &[None, Some(Parameter::Type("TEXT")), None]"#),
        "{code}"
    );
    assert!(code.contains("rest: Some(Parameter::Common)"), "{code}");
}

#[test]
fn function_rules_read_any_argument() {
    let any = FUNCTION.replace("(@integer, _...)", "(any @binary...)");
    let code = compile_one("rules/common/a.inference.toml", &any).unwrap();
    assert!(
        code.contains("second: None,\n        any: Some(0x"),
        "{code}"
    );
    assert_eq!(
        predicates(&code, "any"),
        ["BINARY | BLOB | BYTEA | VARBINARY"]
    );
    assert!(
        code.contains("any_from: 0,\n        any_to: usize::MAX,"),
        "{code}"
    );
    let some = any.replace("(any @binary...)", "(_, any @binary{3})");
    let code = compile_one("rules/common/a.inference.toml", &some).unwrap();
    assert!(code.contains("any_from: 1,\n        any_to: 4,"), "{code}");
    let unconditional = format!(
        "{any}{}",
        FUNCTION
            .replace("(@integer, _...)", "(_...)")
            .replace("test.", "test.all-")
    );
    compile_one("rules/common/a.inference.toml", &unconditional).unwrap();
    let error = error(
        "rules/common/a.inference.toml",
        &format!("{unconditional}{}", any.replace("test.", "test.again-")),
    );
    assert!(error.contains("never applies"), "{error}");
}

#[test]
fn function_rules_name_functions_and_their_own_results() {
    let cases = [
        (
            FUNCTION.replace("SUM", "sum"),
            "\"sum\" is neither an upper-case function",
        ),
        (
            FUNCTION.replace("BIGINT", "@promote"),
            "unknown result type \"@promote\"",
        ),
        (
            FUNCTION.replace("BIGINT", "@argument-as STRING"),
            "unknown result type",
        ),
        (
            FUNCTION.replace("\"aggregate\"", "\"operands\""),
            "unknown nullability \"operands\"",
        ),
    ];
    for (text, expected) in cases {
        let message = error("rules/common/a.inference.toml", &text);
        assert!(message.contains(expected), "{message}");
    }
}

#[test]
fn parameter_types_are_generated_and_checked() {
    let rule = VALID.replace("(@json, _)", "(@json, _: ARRAY<TEXT>)");
    let code = compile_one("rules/common/a.inference.toml", &rule).unwrap();
    assert!(code.contains("left_parameter: None"));
    assert!(code.contains(r#"right_parameter: Some(Parameter::Type("ARRAY<TEXT>"))"#));
    let unknown = VALID.replace("(@json, _)", "(@json: STRING, _)");
    let message = error("rules/common/a.inference.toml", &unknown);
    assert!(
        message.contains("unknown parameter type \"STRING\""),
        "{message}"
    );
}

fn function(id: &str, dialect: &str, name: &str) -> String {
    format!(
        "[[rule]]\nid = {id:?}\nsignatures = [\"{name}(_...) -> TEXT\"]\ndialects = [{dialect:?}]\nnullability = \"strict\"\n\
         reference.postgres = \"Reference\"\nversions.postgres = \">=14\"\ndocs.postgres = \"p.html\"\nreasoning = \"Reason.\"\n"
    )
}

fn extended(dialects: &str, files: &[(&str, String)]) -> Result<String, String> {
    let mut files: Vec<(String, String)> = files
        .iter()
        .map(|(path, text)| (path.to_string(), text.clone()))
        .collect();
    files.push(("rules/dialects.toml".to_string(), dialects.to_string()));
    compile(&files)
}

#[test]
fn an_extending_dialect_reads_the_first_dialect_with_rules_for_a_name() {
    let dialects = "[generic]\nextends = [\"postgres\", \"mysql\"]\nreasoning = \"Reason.\"\n";
    let code = extended(
        dialects,
        &[
            (
                "rules/postgres/a.inference.toml",
                function("pg.both", "postgres", "BOTH"),
            ),
            (
                "rules/mysql/a.inference.toml",
                function("my.both", "mysql", "BOTH") + &function("my.only", "mysql", "ONLY"),
            ),
        ],
    )
    .unwrap();
    let dialects_of = |id: &str| {
        let at = code.find(&format!("id: {id:?}")).unwrap();
        let line = code[at..]
            .lines()
            .find(|l| l.contains("dialects:"))
            .unwrap();
        line.trim().to_string()
    };
    assert_eq!(
        dialects_of("pg.both"),
        r#"dialects: &[SqlDialect::POSTGRES, SqlDialect::Other("generic")],"#
    );
    assert_eq!(dialects_of("my.both"), "dialects: &[SqlDialect::MYSQL],");
    assert_eq!(
        dialects_of("my.only"),
        r#"dialects: &[SqlDialect::MYSQL, SqlDialect::Other("generic")],"#
    );
}

#[test]
fn only_a_flavor_or_a_dialect_without_rules_extends_known_dialects() {
    let message = extended(
        "[postgres]\nextends = [\"mysql\"]\nreasoning = \"R.\"\n",
        &[],
    );
    assert!(message
        .unwrap_err()
        .contains("[postgres] is no flavor of another dialect, so it extends none"));
    let message = extended(
        "[generic]\nextends = [\"oracle\"]\nreasoning = \"R.\"\n",
        &[],
    );
    assert!(message
        .unwrap_err()
        .contains("extends unknown dialect \"oracle\""));
    let message = extended("[generic]\nextends = []\nreasoning = \"R.\"\n", &[]);
    assert!(message.unwrap_err().contains("must not be empty"));
}

const EXTENSIONS: &str = "rules/postgres/extensions/a.inference.toml";

fn hstore_rule(id: &str) -> String {
    VALID.replace("test.long-arrow", id).replace(
        "signatures =",
        "dialects = [\"postgres\"]\nextension = \"hstore\"\nsignatures =",
    )
}

#[test]
fn an_extension_rule_records_its_extension() {
    let code = compile_one(EXTENSIONS, &hstore_rule("test.hstore")).unwrap();
    assert!(code.contains("extension: 0x1,"), "{code}");
    assert!(code.contains("\"hstore\" => 0x1,"));
    assert!(code.contains(r#"EXTENSION_NAMES: &[&str] = &["hstore""#));
}

#[test]
fn an_extension_rule_is_a_known_postgres_extension_in_its_directory() {
    let unknown = hstore_rule("test.x").replace("\"hstore\"", "\"citext\"");
    assert!(error(EXTENSIONS, &unknown).ends_with("unknown extension \"citext\""));
    let elsewhere = error("rules/postgres/a.inference.toml", &hstore_rule("test.x"));
    assert!(
        elsewhere.ends_with(
            "a rule of extension \"hstore\" goes in `rules/postgres/extensions/` with `dialects = [\"postgres\"]`"
        ),
        "{elsewhere}"
    );
    let mysql = hstore_rule("test.x").replace("[\"postgres\"]", "[\"mysql\"]");
    assert!(error(EXTENSIONS, &mysql).contains("goes in `rules/postgres/extensions/`"));
}

#[test]
fn an_extension_rule_neither_hides_nor_conflicts_with_a_dialect_rule() {
    let general = VALID
        .replace("(@json, _)", "(_, _)")
        .replace("-> TEXT", "-> JSONB")
        .replace("signatures =", "dialects = [\"postgres\"]\nsignatures =");
    let files = [
        (
            EXTENSIONS.to_string(),
            hstore_rule("test.hstore").replace("(@json, _)", "(_, _)"),
        ),
        ("rules/postgres/a.inference.toml".to_string(), general),
    ];
    let code = compile(&files).unwrap();
    let first = code.find("id: \"test.hstore\"").unwrap();
    assert!(first < code.find("id: \"test.long-arrow\"").unwrap());
}

#[test]
fn an_operator_may_give_an_array() {
    let rule = VALID.replace("-> TEXT", "-> ARRAY<ARRAY<TEXT>>");
    let code = compile_one("rules/common/a.inference.toml", &rule).unwrap();
    assert!(code.contains(r#"result: RuleType::Sql("ARRAY<ARRAY<TEXT>>")"#));
}

#[test]
fn syntax_is_ruled_by_its_name_and_word() {
    let path = "rules/common/a.inference.toml";
    let signed = |signature: &str| FUNCTION.replace("SUM(@integer, _...)", signature);
    let code = compile_one(path, &signed("Like(@integer, _: TEXT)")).unwrap();
    assert!(code.contains(r#"("Like", 0, 1)"#), "{code}");
    assert!(code.contains(r#"parameters: &[None, Some(Parameter::Type("TEXT"))]"#));
    let code = compile_one(path, &signed("Extract:EPOCH(_)")).unwrap();
    assert!(code.contains(r#"("Extract:EPOCH", 0, 1)"#), "{code}");
    for (signature, expected) in [
        ("Extract:epoch(_)", "is neither an upper-case function"),
        ("LOWER(_)", "a function signature ends with `...`"),
        ("Like()", "a function signature ends with `...`"),
    ] {
        let message = error(path, &signed(signature));
        assert!(message.contains(expected), "{message}");
    }
}

#[test]
fn an_argument_can_be_untyped_or_absent() {
    let path = "rules/common/a.inference.toml";
    let signed = |signature: &str| FUNCTION.replace("SUM(@integer, _...) -> BIGINT", signature);
    let untyped = signed("SUM(@integer, @untyped, _...) -> BIGINT");
    let code = compile_one(path, &untyped).unwrap();
    assert_eq!(predicates(&code, "second"), ["@untyped"]);
    for (other, overlaps) in [
        ("TEXT", true),
        ("@known", true),
        ("DATE", false),
        ("@absent", false),
    ] {
        let other =
            signed(&format!("SUM(_, {other}, _...) -> DOUBLE")).replace("test.", "test.other-");
        let compiled = compile_one(path, &format!("{untyped}{other}"));
        let found = compiled.is_err_and(|message| message.contains("overlaps"));
        assert_eq!(found, overlaps, "{other}");
    }
    let known = signed("SUM(@known, _...) -> DOUBLE").replace("test.", "test.known-");
    compile_one(
        path,
        &format!("{known}{}", signed("SUM(@absent, _...) -> BIGINT")),
    )
    .unwrap();
    let message = error(path, &VALID.replace("@json", "@absent"));
    assert!(
        message.contains("@absent is for the arguments of functions"),
        "{message}"
    );
}

fn rows(signatures: &str) -> String {
    format!("reference = \"Manual\"\ndialects = [\"postgres\"]\nsignatures = [{signatures}]")
}

#[test]
fn rows_become_data_per_dialect() {
    let files = [
        (
            "rules/dialects.toml",
            "[generic]\nextends = [\"postgres\", \"sqlite\"]\nreasoning = \"None.\"".to_string(),
        ),
        (
            "rules/postgres/a.rows.toml",
            rows(
                "'PAIR(TSVECTOR, _...) -> ROW(a INT, b ARRAY<TEXT>?)', 'PAIR(_...) -> SETOF @scalar?'",
            ),
        ),
        (
            "rules/sqlite/a.rows.toml",
            rows("'PAIR | TREE(_...) -> SETOF ROW(key @unknown)'").replace("postgres", "sqlite"),
        ),
    ]
    .map(|(path, text)| (path.to_string(), text));
    let code = compile(&files).unwrap();
    let (_, code) = code.split_once("static ROWS").unwrap();
    for expected in [
        "RowColumn { name: \"a\", sql: Some(\"INT\"), nullable: false }, \
         RowColumn { name: \"b\", sql: Some(\"ARRAY<TEXT>\"), nullable: true }",
        "&[SqlDialect::POSTGRES, SqlDialect::Other(\"generic\")], argument: None, set: true, \
         shape: RowShape::Scalar { nullable: true }",
        "RowsRule { dialects: &[SqlDialect::Sqlite], argument: None, set: true, \
         shape: RowShape::Columns(&[RowColumn { name: \"key\", sql: None, nullable: false }])",
        "RowsRule { dialects: &[SqlDialect::Sqlite, SqlDialect::Other(\"generic\")]",
    ] {
        assert!(code.contains(expected), "{expected}\n{code}");
    }
}

#[test]
fn malformed_rows_are_rejected() {
    let path = "rules/postgres/a.rows.toml";
    for (signatures, expected) in [
        ("'PAIR(_...)'", "is not `Name("),
        (
            "'PAIR(_) -> ROW(a INT)'",
            "takes `(_...)` or `(types, _...)`",
        ),
        ("'Pair(_...) -> ROW(a INT)'", "names an upper-case function"),
        ("'PAIR(_...) -> INT'", "returns `[SETOF ]ROW("),
        ("'PAIR(_...) -> @scalar'", "returns `[SETOF ]ROW("),
        ("'PAIR(_...) -> ROW(a)'", "column \"a\" is not `name TYPE`"),
        ("'PAIR(_...) -> ROW(a-b INT)'", "column \"a-b INT\" is not"),
        (
            "'PAIR(_...) -> ROW(a WORD)'",
            "unknown column type \"WORD\"",
        ),
        ("'PAIR(WORD, _...) -> ROW(a INT)'", "unknown operand type"),
        (
            "'PAIR(_...) -> SETOF @scalar', 'PAIR(JSON, _...) -> ROW(a INT)'",
            "an earlier signature of PAIR hides",
        ),
        ("1", "invalid type"),
    ] {
        let message = error(path, &rows(signatures));
        assert!(
            message.starts_with(path) && message.contains(expected),
            "{message}"
        );
    }
    let good = rows("'PAIR(_...) -> SETOF @scalar'");
    for (from, to, expected) in [
        ("[\"postgres\"]", "[]", "`dialects` is empty"),
        ("\"postgres\"", "\"oracle\"", "unknown dialect \"oracle\""),
        ("\"Manual\"", "\" \"", "`reference` must not be empty"),
    ] {
        let message = error(path, &good.replace(from, to));
        assert!(message.contains(expected), "{message}");
    }
}

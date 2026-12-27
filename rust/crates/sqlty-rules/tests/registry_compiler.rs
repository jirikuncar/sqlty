//! The rule page compiler of `build.rs`: what it accepts, and the file each error names.

#![expect(clippy::expect_used, reason = "a failed setup fails the test")]

#[path = "../compile.rs"]
#[allow(dead_code, unreachable_pub)]
mod compile;

use compile::compile;

const PAGE: &str = "---
order: 10
group: \"names\"
severity: \"warn\"
fixable: false
summary: \"Two \\\"tables\\\" meet\"
origin: \"SQL\"
---

# chasm-join

Default severity: **warn**

## What it does

Something.

## Why is this bad?

Because.
";

fn page(name: &str, text: &str) -> (String, String) {
    (name.to_string(), text.to_string())
}

fn error(text: &str) -> String {
    compile(&[page("chasm-join.md", text)]).expect_err("the page must not compile")
}

#[test]
fn a_page_becomes_a_variant_and_its_tables() {
    let code = compile(&[page("chasm-join.md", PAGE)]).expect("compiles");
    assert!(code
        .contains("pub enum Rule {\n    #[doc = \"Two \\\"tables\\\" meet\"]\n    ChasmJoin,\n}"));
    assert!(code.contains("pub const COUNT: usize = 1;"));
    assert!(code.contains("pub const SQL: &'static [Rule] = &[\n        Rule::ChasmJoin,\n    ];"));
    assert!(code.contains("Rule::ChasmJoin => \"chasm-join\","));
    assert!(code.contains("Rule::ChasmJoin => Severity::Warn,"));
    assert!(code.contains("Rule::ChasmJoin => Group::Names,"));
    assert!(code.contains("\"chasm-join\" => Some(Rule::ChasmJoin),"));
    assert!(code.contains("(\"chasm-join.md\", \"# chasm-join\\n"));
    assert!(!code.contains("order: 10"));
}

#[test]
fn a_page_is_kept_without_the_markers_of_its_generated_section() {
    let marked = PAGE.replace(
        "Something.\n",
        "Something.\n\n<!-- generated:patterns -->\n## What it matches\n\n<!-- /generated:patterns -->\n",
    );
    let code = compile(&[page("chasm-join.md", &marked)]).expect("compiles");
    assert!(
        code.contains(r"Something.\n\n## What it matches\n\n## Why"),
        "{code}"
    );
}

#[test]
fn a_page_with_crlf_lines_compiles_as_with_lf() {
    let crlf = compile(&[page("chasm-join.md", &PAGE.replace('\n', "\r\n"))]).expect("compiles");
    assert_eq!(
        crlf,
        compile(&[page("chasm-join.md", PAGE)]).expect("compiles")
    );
}

#[test]
fn rules_are_listed_by_order_and_pages_by_file_name() {
    let second = PAGE
        .replace("order: 10", "order: 5")
        .replace("chasm-join", "a-rule");
    let second = second.replace("origin: \"SQL\"", "origin: \"Python\"");
    let code =
        compile(&[page("chasm-join.md", PAGE), page("a-rule.md", &second)]).expect("compiles");
    assert!(code.find("ARule,").expect("listed") < code.find("ChasmJoin,").expect("listed"));
    assert!(
        code.find("(\"a-rule.md\"").expect("paged")
            < code.find("(\"chasm-join.md\"").expect("paged")
    );
    assert!(code.contains("pub const SQL: &'static [Rule] = &[\n        Rule::ChasmJoin,\n    ];"));
    assert!(code.contains("Rule::ARule => false,"));
}

#[test]
fn a_page_without_a_valid_head_names_the_file_and_the_part() {
    let cases = [
        ("# chasm-join\n".to_string(), "missing front matter"),
        ("---\norder: 10\n".to_string(), "unterminated front matter"),
        (
            PAGE.replace("\"names\"", "\"nothing\""),
            "unknown group \"nothing\" (expected row-type, query",
        ),
    ];
    for (text, start) in cases {
        let message = error(&text);
        assert!(
            message.starts_with(&format!("chasm-join.md: {start}")),
            "{message}"
        );
    }
}

#[test]
fn a_page_that_breaks_a_rule_names_the_file_and_the_rule() {
    let summary = "summary: \"Two \\\"tables\\\" meet\"";
    #[rustfmt::skip]
    let cases = [
        ("---\n\n#", "---\n#", "front matter must be followed by a blank line"),
        ("severity: \"warn\"", "severity: \"loud\"", "unknown severity \"loud\" (expected error, warn, ignore)"),
        ("\"SQL\"", "\"rust\"", "unknown origin \"rust\" (expected SQL, Python, Migration or Schema)"),
        (summary, "summary: \" \"", "the summary is empty"),
        ("# chasm-join", "# other", "the page must start with `# chasm-join`"),
        ("**warn**", "**error**", "missing the line `Default severity: **warn**`"),
        ("## What it does", "## What", "missing the section `## What it does`"),
        ("## Why is this bad?", "## Why", "missing the section `## Why is this bad?`"),
    ];
    for (from, to, message) in cases {
        assert_eq!(
            error(&PAGE.replace(from, to)),
            format!("chasm-join.md: {message}"),
            "{from} -> {to}"
        );
    }
}

#[test]
fn an_unknown_key_is_an_error() {
    let message = error(&PAGE.replace("order: 10", "order: 10\nname: \"x\""));
    assert!(
        message.starts_with("chasm-join.md: front matter"),
        "{message}"
    );
    assert!(message.contains("unknown field `name`"), "{message}");
}

#[test]
fn orders_must_differ() {
    let other = PAGE.replace("chasm-join", "a-rule");
    let message = compile(&[page("chasm-join.md", PAGE), page("a-rule.md", &other)])
        .expect_err("the pages must not compile");
    assert_eq!(
        message,
        "chasm-join.md: order 10 is also the order of a-rule.md"
    );
}

#[test]
fn a_page_is_a_markdown_file_named_in_kebab_case() {
    let message = compile(&[page("chasm-join.txt", PAGE)]).expect_err("not a page");
    assert_eq!(message, "chasm-join.txt: a rule page must be a .md file");
    for name in ["Chasm.md", "-a.md", "a--b.md", "1a.md", "a_b.md"] {
        let message = compile(&[page(name, PAGE)]).expect_err("not a rule name");
        assert!(message.contains("kebab-case"), "{name}: {message}");
    }
}

#[test]
fn at_most_128_rules() {
    let pages: Vec<_> = (0..129u32)
        .map(|i| {
            let name = format!(
                "rule-{}",
                char::from(b'a' + (i / 26) as u8).to_string()
                    + &char::from(b'a' + (i % 26) as u8).to_string()
            );
            let text = PAGE
                .replace("chasm-join", &name)
                .replace("order: 10", &format!("order: {i}"));
            (format!("{name}.md"), text)
        })
        .collect();
    assert!(compile(&pages[..128]).is_ok());
    let message = compile(&pages).expect_err("too many");
    assert_eq!(message, "129 rule pages, but a RuleSet holds at most 128");
}

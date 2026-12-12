//! The definition compiler of `build.rs`: what it accepts, and the error each mistake gives.

#![expect(clippy::expect_used, reason = "a failed setup fails the test")]

#[path = "../compile.rs"]
#[allow(dead_code, unreachable_pub)]
mod compile;

use compile::compile;

const HEAD: &str = r#"[driver]
id = "python.demo"
language = "python"
package = "demo"
dialects = ["postgres"]
reference = "demo 1.0 documentation"
docs = "https://example.com/demo"
versions = ">=1.0"
reasoning = "Demo loads values its own way."
"#;

const VALUES: &str = r#"
[[values]]
id = "python.demo.json"
reference = "demo 1.0 documentation, types"
docs = "https://example.com/demo#types"
versions = ">=1.0"
reasoning = "Demo returns json as text."
reads = { JSON = "str" }
"#;

fn error(path: &str, text: &str) -> String {
    compile(&[(path.to_string(), text.to_string())]).expect_err("must not compile")
}

#[test]
fn a_definition_compiles_into_a_table() {
    let code = compile(&[(
        "drivers/python/demo.driver.toml".into(),
        format!("{HEAD}{VALUES}"),
    )])
    .expect("compiles");
    assert!(code.contains(r#"Values { id: "python.demo.json", reads: &[("JSON", "str")] }"#));
}

#[test]
fn the_path_names_the_language_and_the_driver() {
    let path = "drivers/python/other.driver.toml";
    assert_eq!(
        error(path, HEAD),
        format!(r#"{path}: [driver] id must be "python.other""#)
    );
    let path = "drivers/rust/demo.driver.toml";
    assert_eq!(
        error(path, HEAD),
        format!(r#"{path}: unknown language "rust""#)
    );
    assert_eq!(
        error("drivers/demo.toml", HEAD),
        "drivers/demo.toml: a definition must be drivers/<language>/<driver>.driver.toml"
    );
}

#[test]
fn every_entry_carries_its_provenance() {
    let path = "drivers/python/demo.driver.toml";
    let text = format!("{HEAD}{VALUES}").replace(
        "reasoning = \"Demo returns json as text.\"",
        "reasoning = \" \"",
    );
    assert_eq!(
        error(path, &text),
        format!("{path}: python.demo.json: reasoning is empty")
    );
    let text = format!("{HEAD}{VALUES}").replace("https://example.com/demo#types", "example.com");
    assert_eq!(
        error(path, &text),
        format!("{path}: python.demo.json: docs must be an https:// link")
    );
    let text =
        format!("{HEAD}{VALUES}").replace("reference = \"demo 1.0 documentation, types\"\n", "");
    assert!(error(path, &text).contains("missing field `reference`"));
}

#[test]
fn ids_dialects_and_keys_are_checked() {
    let path = "drivers/python/demo.driver.toml";
    let text = format!("{HEAD}{VALUES}").replace("python.demo.json", "python.other.json");
    assert_eq!(
        error(path, &text),
        format!(r#"{path}: python.other.json: an entry id must start with "python.demo""#)
    );
    let text = format!("{HEAD}{VALUES}{VALUES}");
    assert_eq!(
        error(path, &text),
        format!(r#"{path}: id "python.demo.json" is used twice"#)
    );
    let text = HEAD.replace(r#"["postgres"]"#, r#"["postgresql"]"#);
    assert_eq!(
        error(path, &text),
        format!(r#"{path}: [driver] unknown dialect "postgresql""#)
    );
    assert!(error(path, &format!("{HEAD}extra = 1\n")).contains("unknown field `extra`"));
    let text = format!("{HEAD}{VALUES}").replace(r#"{ JSON = "str" }"#, "{ JSON = 1 }");
    assert_eq!(
        error(path, &text),
        format!("{path}: python.demo.json: reads.JSON is not a string")
    );
}

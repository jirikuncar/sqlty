//! The definition compiler of `build.rs`: what it accepts, and the error each mistake gives.

#[path = "../compile.rs"]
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
    compile(&[(path.to_string(), text.to_string())])
        .err()
        .unwrap_or_default()
}

#[test]
fn a_definition_compiles_into_a_table() {
    let code = compile(&[(
        "drivers/python/demo.driver.toml".into(),
        format!("{HEAD}{VALUES}"),
    )])
    .unwrap_or_else(|error| error);
    assert!(code.contains(r#"Values { id: "python.demo.json", dialects: &[], reads: &[("JSON", &["str"])], arrays: &[], binds: &[], computed: &[], classes: &[], otherwise: None, unreadable: &[], baseline: false }"#));
    assert!(code.contains(r#"title: "demo","#));
}

#[test]
fn go_values_are_lists_and_keys_are_names_or_kinds() {
    let path = "drivers/go/demo.driver.toml";
    let head = HEAD.replace("python", "go");
    let values = VALUES.replace("python", "go");
    let code = compile(&[(
        path.into(),
        format!("{head}{values}")
            .replace(r#"{ JSON = "str" }"#, r#"{ int32 = ["int32", "int64"] }"#)
            + "binds = { BOOLEAN = [\"int64\"] }\n",
    )])
    .unwrap_or_else(|error| error);
    assert!(code.contains(r#"reads: &[("int32", &["int32", "int64"])], arrays: &[], binds: &[("BOOLEAN", &["int64"])]"#));
    assert_eq!(
        error(path, &format!("{head}{values}")),
        format!("{path}: go.demo.json: reads.JSON is not a list of types")
    );
    let text = format!("{HEAD}{VALUES}").replace("JSON =", "jsonish =");
    assert!(error("drivers/python/demo.driver.toml", &text)
        .contains("python.demo.json: reads.jsonish is neither a SQL type name nor one of bool, "));
    let text = format!("{HEAD}{VALUES}classes = {{ int = 1 }}\n");
    assert!(error("drivers/python/demo.driver.toml", &text)
        .ends_with("python.demo.json: classes.int is not a string"));
}

#[test]
fn a_dialect_has_one_default_driver() {
    let first = format!(
        "{}{VALUES}",
        HEAD.replace("dialects", "default = true\ndialects")
    );
    let second = first.replace("demo", "other");
    assert_eq!(
        compile(&[
            ("drivers/python/demo.driver.toml".into(), first),
            ("drivers/python/other.driver.toml".into(), second),
        ])
        .err()
        .unwrap_or_default(),
        "python.other: a second default for python postgres"
    );
    let text = format!("{HEAD}{VALUES}baseline = true\n");
    assert_eq!(
        error("drivers/python/demo.driver.toml", &text),
        "drivers/python/demo.driver.toml: python.demo.json: baseline needs a default driver"
    );
    let bare = HEAD.replace("dialects", "default = true\ndialects");
    assert_eq!(
        error("drivers/python/demo.driver.toml", &bare),
        "python.demo: default needs values"
    );
}

#[test]
fn a_language_has_one_composer() {
    let first = HEAD.replace("[driver]\n", "[driver]\ncomposes = \"demo.sql\"\n");
    let second = first.replace("demo", "other");
    assert_eq!(
        compile(&[
            ("drivers/python/demo.driver.toml".into(), first.clone()),
            ("drivers/python/other.driver.toml".into(), second),
        ])
        .err()
        .unwrap_or_default(),
        "python.other: a second composer for python"
    );
    let go = first.replace("python", "go");
    assert!(compile(&[
        ("drivers/python/demo.driver.toml".into(), first),
        ("drivers/go/demo.driver.toml".into(), go),
    ])
    .is_ok());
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
    assert!(error(path, &format!("{HEAD}extra = 1\n")).contains("unknown field `extra`"));
    let composes = HEAD.replace("[driver]\n", "[driver]\ncomposes = \"other.sql\"\n");
    assert_eq!(
        error(path, &composes),
        format!(r#"{path}: [driver] composes "other.sql" is not a module of demo"#)
    );
    let composes = composes.replace("other.sql", "demo.sql");
    assert!(compile(&[(path.into(), composes)])
        .is_ok_and(|code| code.contains(r#"composes: Some("demo.sql")"#)));
    let text = format!("{HEAD}{VALUES}").replace(r#"{ JSON = "str" }"#, "{ JSON = 1 }");
    assert_eq!(
        error(path, &text),
        format!("{path}: python.demo.json: reads.JSON is not a string")
    );
}

const CALL: &str = r#"
[[calls]]
id = "python.demo.run"
methods = ["run"]
params = "argument"
reference = "demo 1.0 documentation, run"
docs = "https://example.com/demo#run"
versions = ">=1.0"
reasoning = "Run takes one sequence of parameters."
"#;

#[test]
fn a_call_compiles_with_its_shape() {
    let code = compile(&[(
        "drivers/python/demo.driver.toml".into(),
        format!("{HEAD}{CALL}"),
    )])
    .unwrap_or_else(|error| error);
    assert!(code.contains(
        r#"methods: &["run"], functions: &[], on: On::Receiver, query: 0, params: Params::Argument"#
    ));
}

#[test]
fn calls_and_behaviours_are_checked() {
    let path = "drivers/python/demo.driver.toml";
    let run = format!("{HEAD}{CALL}");
    assert_eq!(
        error(path, &run.replace("argument", "tuple")),
        format!("{path}: python.demo.run: params: \"tuple\" is not one of argument, mapping, rows, variadic, variadic-rows")
    );
    assert_eq!(
        error(path, &run.replace("methods = [\"run\"]", "")),
        format!("{path}: python.demo.run: declares either methods or functions")
    );
    assert_eq!(
        error(
            path,
            &run.replace("methods = [\"run\"]", "functions = [\"run\"]")
        ),
        format!("{path}: python.demo.run: function \"run\" is not a qualified name")
    );
    assert_eq!(
        error(path, &run.replace("params =", "on = \"objects\"\nparams =")),
        format!("{path}: python.demo.run: on must be receiver, any or .<attribute>")
    );
    assert_eq!(
        error(
            path,
            &run.replace("params =", "rows = true\nbuilds-rows = true\nparams =")
        ),
        format!("{path}: python.demo.run: rows and builds-rows exclude each other")
    );
    assert_eq!(
        error(path, &run.replace("params =", "dest = \"many\"\nparams =")),
        format!("{path}: python.demo.run: dest \"many\" is not one or slice")
    );
    assert_eq!(
        error(
            path,
            &run.replace("params =", "dest-names = \"camel\"\nparams =")
        ),
        format!("{path}: python.demo.run: dest-names \"camel\" is not lower or snake")
    );
    assert_eq!(
        error(
            path,
            &run.replace(
                "methods = [\"run\"]",
                "functions = [\"demo.run\"]\non = \"any\""
            )
        ),
        format!("{path}: python.demo.run: on applies to methods only")
    );
    let receiver = "\n[[receivers]]\nid = \"python.demo.conn\"\nreference = \"r\"\ndocs = \"https://example.com\"\nversions = \"1\"\nreasoning = \"r\"\n";
    assert_eq!(
        error(path, &format!("{HEAD}{receiver}")),
        format!("{path}: python.demo.conn: declares no classes, constructors or objects")
    );
    let head = HEAD.replace("dialects", "behaviours = [\"fast\"]\ndialects");
    assert!(error(path, &head).starts_with(&format!(
        "{path}: [driver] behaviours: \"fast\" is not one of"
    )));
    let head = HEAD.replace(
        "dialects",
        "placeholders = { mysql = \"dollar\" }\ndialects",
    );
    assert!(error(path, &head).starts_with(&format!(
        "{path}: [driver] placeholders: \"dollar\" is not one of"
    )));
}

#[test]
fn sent_types_are_strict_or_typed() {
    let path = "drivers/python/demo.driver.toml";
    let sends = VALUES
        .replace("[[values]]", "[[sends]]")
        .replace(r#"reads = { JSON = "str" }"#, "");
    assert_eq!(
        error(path, &format!("{HEAD}{sends}")),
        "drivers/python/demo.driver.toml: python.demo.json: declares no strict or types"
    );
    let typed = format!("{HEAD}{sends}types = {{ int = \"INT\" }}\n");
    let code = compile(&[(path.into(), typed)]).unwrap_or_else(|error| error);
    assert!(
        code.contains(r#"Sends { id: "python.demo.json", strict: &[], types: &[("int", "INT")] }"#)
    );
}

#[test]
fn templates_and_codecs_are_checked() {
    let path = "drivers/python/demo.driver.toml";
    let source = |table: &str, id: &str| {
        format!("\n{table}\nid = \"python.demo.{id}\"\nreference = \"demo\"\ndocs = \"https://example.com\"\nversions = \">=1.0\"\nreasoning = \"Demo.\"\n")
    };
    let templates = |keys: &str| format!("{HEAD}{}{keys}", source("[templates]", "templates"));
    let codecs = |types: &str| {
        let keys = format!("names = [\"int@1\"]\ndecodes = [{types}]\n");
        format!("{HEAD}{}{keys}", source("[[codecs]]", "codecs"))
    };
    let code = compile(&[(
        path.into(),
        templates("transform = \"{type}[]\"\ntokens = { Uuid = \"{}::uuid\" }\nin-list = [\"a\", \"b\"]\ncodecs = { int32 = \"int@1\" }\n"),
    )])
    .unwrap_or_else(|error| error);
    assert!(code.contains(r#"transform: Some("{type}[]"), fragments: &[], fragment_tags: &[], counts: &[], helpers: &[], tokens: &[("Uuid", "{}::uuid")], in_list: Some(["a", "b"])"#));
    let code = compile(&[(path.into(), codecs("\"int32\""))]).unwrap_or_else(|error| error);
    assert!(code.contains(
        r#"Codecs { id: "python.demo.codecs", names: &["int@1"], decodes: &["int32"] }"#
    ));
    for (text, expected) in [
        (
            templates("transform = \"[]\"\n"),
            "python.demo.templates: transform \"[]\" has no one {type}",
        ),
        (
            templates("tokens = { Uuid = \"uuid\" }\n"),
            "python.demo.templates: tokens.Uuid has no one {}",
        ),
        (
            templates("codecs = { int = \"int@1\" }\n"),
            "python.demo.templates: codecs.int is neither a SQL type name nor one of bool, ",
        ),
        (
            codecs("\"int\""),
            "python.demo.codecs: decodes.int is neither a SQL type name nor one of bool, ",
        ),
    ] {
        assert!(
            error(path, &text).starts_with(&format!("{path}: {expected}")),
            "{expected}"
        );
    }
}

#[test]
fn values_hold_for_dialects_of_the_driver_and_name_a_type() {
    let path = "drivers/python/demo.driver.toml";
    let of = |dialect: &str| format!("{HEAD}{VALUES}dialects = [\"{dialect}\"]\n");
    assert_eq!(error(path, &of("postgres")), "");
    assert_eq!(
        error(path, &of("mysql")),
        format!("{path}: python.demo.json: dialects \"mysql\" is not one of the driver's")
    );
    let bare = format!("{HEAD}{VALUES}").replace("reads = { JSON = \"str\" }\n", "");
    assert_eq!(
        error(path, &bare),
        format!("{path}: python.demo.json: declares no reads or unreadable")
    );
    assert_eq!(error(path, &format!("{bare}unreadable = [\"JSON\"]\n")), "");
}

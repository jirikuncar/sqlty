//! The `sqlty` executable on the cases of `tests/cli`; `TRYCMD=overwrite` rewrites them.

#[test]
fn cli() {
    let venv = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/cli/venv");
    trycmd::TestCases::new()
        .register_bin("sqlty", std::path::Path::new(env!("CARGO_BIN_EXE_sqlty")))
        .env("VIRTUAL_ENV", venv)
        .env("SQLTY_CONFIG_FILE", "")
        .env("FORCE_COLOR", "")
        .env("NO_COLOR", "")
        .insert_var("[VERSION]", env!("CARGO_PKG_VERSION"))
        .expect("a new variable")
        .case("tests/cli/*.md")
        .case("tests/cli/*.toml");
}

#[test]
fn reference_names_each_command_and_how_its_options_are_written() {
    let commands = sqlty_cli::reference();
    let names: Vec<&str> = commands
        .iter()
        .map(|command| command.name.as_str())
        .collect();
    assert_eq!(names[..3], ["sqlty", "rewrite", "strip"]);
    let complete = commands.iter().find(|command| command.name == "complete");
    let complete = complete.expect("complete is a command");
    assert_eq!(
        complete.usage,
        "sqlty complete [OPTIONS] <FILE:LINE:COL> [PATHS]..."
    );
    let invocations: Vec<&str> = complete
        .options
        .iter()
        .map(|(name, _)| name.as_str())
        .collect();
    for invocation in [
        "FILE:LINE:COL",
        "PATHS ...",
        "--dialect DIALECT",
        "--python-version {3.12,3.13,3.14,3.15}",
        "-c, --config KEY=VALUE",
        "--isolated",
        "-h, --help",
    ] {
        assert!(
            invocations.contains(&invocation),
            "{invocation}: {invocations:?}"
        );
    }
    let (_, help) = &complete.options[0];
    assert!(help.starts_with("The cursor: a Python file"), "{help}");
}

#[test]
fn rewrite_of_standard_input_that_is_not_utf8_exits_2_and_prints_nothing() {
    use std::io::Write;
    let mut child = std::process::Command::new(env!("CARGO_BIN_EXE_sqlty"))
        .args(["rewrite", "-", "--isolated"])
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped())
        .spawn()
        .expect("sqlty starts");
    child
        .stdin
        .take()
        .expect("piped stdin")
        .write_all(b"q = \"\xff\"\n")
        .expect("stdin takes the bytes");
    let output = child.wait_with_output().expect("sqlty exits");
    assert_eq!(output.status.code(), Some(2));
    assert!(output.stdout.is_empty());
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(stderr.contains("standard input"), "{stderr}");
}

use std::io::{BufRead, BufReader, Write};
use std::process::{ChildStdin, ChildStdout, Command, Stdio};
use std::sync::{LazyLock, Mutex};

/// A Python string literal of `text`: a JSON string is one.
pub fn literal(text: &str) -> String {
    serde_json::to_string(text).expect("a JSON string")
}

const SERVER: &str = r#"
import json, sys
for line in sys.stdin:
    try:
        exec(compile(json.loads(line), "<rewritten>", "exec"), {})
        print("null", flush=True)
    except BaseException as error:
        print(json.dumps(repr(error)), flush=True)
"#;

fn interpreter() -> String {
    std::env::var("SQLTY_FUZZ_PYTHON").unwrap_or_else(|_| "python3".into())
}

/// The `(major, minor)` version of the interpreter [`run`] uses.
pub fn version() -> (u8, u8) {
    static VERSION: LazyLock<(u8, u8)> = LazyLock::new(|| {
        let python = interpreter();
        let output = Command::new(&python)
            .args(["-c", "import sys; print(*sys.version_info[:2])"])
            .output()
            .unwrap_or_else(|error| panic!("{python} runs (set SQLTY_FUZZ_PYTHON): {error}"));
        let text = String::from_utf8(output.stdout).expect("a version");
        let (major, minor) = text.trim().split_once(' ').expect("major and minor");
        (
            major.parse().expect("a major"),
            minor.parse().expect("a minor"),
        )
    });
    *VERSION
}

static INTERPRETER: LazyLock<Mutex<(ChildStdin, BufReader<ChildStdout>)>> = LazyLock::new(|| {
    let python = interpreter();
    #[expect(
        clippy::zombie_processes,
        reason = "it exits once the tests close its stdin"
    )]
    let mut child = Command::new(&python)
        .args(["-c", SERVER])
        .env(
            "PYTHONPATH",
            concat!(
                env!("CARGO_MANIFEST_DIR"),
                "/../../src:",
                env!("CARGO_MANIFEST_DIR"),
                "/../.."
            ),
        )
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap_or_else(|error| panic!("{python} runs (set SQLTY_FUZZ_PYTHON): {error}"));
    let stdout = BufReader::new(child.stdout.take().expect("piped stdout"));
    Mutex::new((child.stdin.take().expect("piped stdin"), stdout))
});

/// Run `source` as a module of its own; the error it raises, if any.
pub fn run(source: &str) -> Result<(), String> {
    let (stdin, stdout) = &mut *INTERPRETER
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    writeln!(stdin, "{}", literal(source)).expect("Python reads");
    let mut reply = String::new();
    stdout.read_line(&mut reply).expect("Python answers");
    match serde_json::from_str::<Option<String>>(&reply) {
        Ok(None) => Ok(()),
        Ok(Some(error)) => Err(error),
        Err(_) => Err("Python exited".into()),
    }
}

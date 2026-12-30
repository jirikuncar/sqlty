//! The `sqlty` executable where `tests/cli` cannot follow it: without git, and the language server.

#![expect(clippy::expect_used, reason = "a failed setup fails the test")]

use std::path::{Path, PathBuf};
use std::process::{Command, Output};

fn project(name: &str, files: &[(&str, &str)]) -> PathBuf {
    let root = std::env::temp_dir().join(format!("sqlty-exe-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    std::fs::create_dir_all(&root).expect("creates");
    for (path, text) in files {
        let path = root.join(path);
        std::fs::create_dir_all(path.parent().expect("a parent")).expect("creates");
        std::fs::write(path, text).expect("writes");
    }
    root
}

fn sqlty(root: &Path, args: &[&str], env: &[(&str, &str)]) -> (i32, String, String) {
    let Output {
        status,
        stdout,
        stderr,
    } = Command::new(env!("CARGO_BIN_EXE_sqlty"))
        .args(args)
        .current_dir(root)
        .env_remove("SQLTY_CONFIG_FILE")
        .env_remove("SQLTY_OUTPUT_FORMAT")
        .env_remove("VIRTUAL_ENV")
        .env_remove("CONDA_PREFIX")
        .env_remove("FORCE_COLOR")
        .env_remove("NO_COLOR")
        .envs(env.iter().copied())
        .output()
        .expect("runs");
    let text = |data: Vec<u8>| String::from_utf8(data).expect("UTF-8");
    (status.code().expect("exits"), text(stdout), text(stderr))
}

const SCHEMA: (&str, &str) = ("schema.sql", "CREATE TABLE users (id INT NOT NULL);");
const QUERIES: (&str, &str) = (
    "app/a.py",
    "q = \"--sql\\nSELECT nope FROM users\"\nr = \"--sql\\nSELECT id FROM users\"\n",
);

#[test]
fn checks_against_a_schema_file_without_git() {
    let config = ("pyproject.toml", "[tool.sqlty]\nschema = \"schema.sql\"\n");
    let schema = (
        "schema.sql",
        "CREATE TABLE users (id INT NOT NULL, bio TEXT);",
    );
    let old = ("old.sql", "CREATE TABLE users (id INT NOT NULL);");
    let query = ("app/a.py", "q = \"--sql\\nSELECT bio FROM users\"\n");
    let root = project("breaking", &[config, schema, old, query]);
    let (code, out, err) = sqlty(
        &root,
        &["breaking", "--against", "old.sql"],
        &[("PATH", "/nonexistent")],
    );
    assert_eq!(code, 1, "{out}{err}");
    assert!(
        out.contains("column `bio` does not exist in `users`"),
        "{out}"
    );
    assert_eq!(
        err,
        "sqlty: old.sql has no queries; skipping the backward check\n"
    );
    std::fs::remove_dir_all(&root).expect("removes");
}

#[test]
fn keeps_json_output_apart_from_what_fix_reports() {
    let config = ("pyproject.toml", "[tool.sqlty]\nschema = \"schema.sql\"\n");
    let stale = (
        "app/a.py",
        "from sqlty import SQL\nq = SQL[tuple[str]](\"--sql\\nSELECT id FROM users\")\n",
    );
    let root = project("json", &[config, SCHEMA, stale]);
    let args = ["check", "--fix", "-v", "--output-format", "json"];
    assert_eq!(
        sqlty(&root, &args, &[]),
        (0, "[]\n".to_string(), "Fixed app/a.py\n".to_string())
    );
    std::fs::remove_dir_all(&root).expect("removes");
}

#[test]
fn fix_keeps_the_line_endings_of_a_query_file_and_skips_one_it_cannot_read() {
    let config = (
        "pyproject.toml",
        "[tool.sqlty]\nschema = \"schema.sql\"\nqueries = \"queries\"\n",
    );
    let star = "\u{feff}-- name: users :many\r\nSELECT *\r\nFROM users;\n-- end\r\n";
    let glued = "-- name: glued :many\nSELECT*FROM users;\n";
    let root = project(
        "query-fix",
        &[
            config,
            SCHEMA,
            ("queries/a.sql", star),
            ("queries/c.sql", glued),
        ],
    );
    std::fs::write(root.join("queries/b.sql"), b"SELECT '\xff'").expect("writes");
    let args = ["check", "--fix", "-v", "--output-format", "json"];
    let (code, out, err) = sqlty(&root, &args, &[]);
    assert_eq!((code, out.as_str()), (2, "[]\n"), "{err}");
    assert!(err.starts_with("Fixed queries/a.sql\n"), "{err}");
    assert!(err.contains("b.sql: not UTF-8; skipped"), "{err}");
    let fixed = std::fs::read_to_string(root.join("queries/a.sql")).expect("reads");
    assert_eq!(fixed, star.replace('*', "id"));
    let fixed = std::fs::read_to_string(root.join("queries/c.sql")).expect("reads");
    assert_eq!(fixed, glued.replace('*', " id "));
    std::fs::remove_dir_all(&root).expect("removes");
}

#[test]
fn writes_ascii_json_and_sarif_uris_for_any_file_name() {
    let config = ("pyproject.toml", "[tool.sqlty]\nschema = \"schema.sql\"\n");
    let query = "q = \"--sql\\nSELECT é😀 FROM users\"\n";
    let root = project("escapes", &[config, SCHEMA, ("a b%.py", query)]);
    let (code, out, _) = sqlty(&root, &["check", "--output-format", "json"], &[]);
    assert_eq!(code, 1, "{out}");
    assert!(
        out.contains(r#""message": "column `\u00e9\ud83d\ude00` does not exist in `users`""#),
        "{out}"
    );
    assert!(out.is_ascii(), "{out}");
    let absolute = root.join("a b%.py");
    let args = [
        "check",
        "--output-format",
        "sarif",
        absolute.to_str().expect("UTF-8"),
    ];
    let (_, out, _) = sqlty(&root, &args, &[]);
    let uri = format!("\"uri\": \"file://{}/a%20b%25.py\"", root.display());
    assert!(out.contains(&uri), "{uri}\n{out}");
    assert!(!out.contains("\"fixes\""), "{out}");
    std::fs::remove_dir_all(&root).expect("removes");
}

#[cfg(unix)]
#[test]
fn escapes_a_backslash_in_a_file_name_and_writes_it_as_a_slash_in_sarif() {
    let config = ("pyproject.toml", "[tool.sqlty]\nschema = \"schema.sql\"\n");
    let root = project("backslash", &[config, SCHEMA, (r"app\q.py", QUERIES.1)]);
    let (_, out, _) = sqlty(&root, &["check", "--output-format", "json"], &[]);
    assert!(out.contains(r#""file": "app\\q.py""#), "{out}");
    let (_, out, _) = sqlty(&root, &["check", "--output-format", "sarif"], &[]);
    assert!(out.contains(r#""uri": "app/q.py""#), "{out}");
    std::fs::remove_dir_all(&root).expect("removes");
}

#[test]
fn walks_as_the_discovery_flags_say() {
    let config = ("pyproject.toml", "[tool.sqlty]\nschema = \"schema.sql\"\n");
    let generated = ("app/gen.py", "q = \"--sql\\nSELECT nope FROM users\"\n");
    let files = [
        config,
        SCHEMA,
        ("app/q.py", "q = \"--sql\\nSELECT id FROM users\"\n"),
        ("app/.gitignore", "gen.py\n"),
        generated,
        ("app/.git/HEAD", ""),
    ];
    let root = project("walk", &files);
    for (args, found) in [
        (&["check", "--respect-gitignore"][..], 0),
        (&["check", "--no-respect-gitignore"][..], 1),
        (&["check", "--exclude", "gen.py"][..], 0),
        (&["check", "-c", "exclude = [\"gen.py\"]"][..], 0),
        (&["check", "-c", "extend-exclude = [\"gen.py\"]"][..], 0),
    ] {
        let (code, out, err) = sqlty(&root, args, &[]);
        assert_eq!(code, found, "{args:?}: {out}{err}");
    }
    std::fs::remove_dir_all(&root).expect("removes");
}

#[test]
fn finds_the_python_environment_from_the_project() {
    let config = (
        "pkg/pyproject.toml",
        "[tool.sqlty]\nschema = \"schema.sql\"\n\
         [[tool.sqlty.functions]]\nimport-path = \"dbhelp.fetch\"\nquery-param = \"sql\"\n",
    );
    let files = [
        config,
        ("pkg/schema.sql", SCHEMA.1),
        ("pkg/.venv/pyvenv.cfg", "version = 3.13.0\n"),
        (
            "pkg/.venv/lib/python3.13/site-packages/dbhelp.py",
            "def fetch(sql): ...\n",
        ),
        (
            "pkg/app/q.py",
            "from dbhelp import fetch\nfetch(\"SELECT nope FROM users\")\n",
        ),
    ];
    let root = project("venv", &files);
    let (code, out, err) = sqlty(&root, &["check", "--project", "pkg"], &[]);
    assert_eq!(code, 1, "{out}{err}");
    assert!(out.starts_with("pkg/app/q.py:2: [unknown-column]"), "{out}");
    let (code, out, err) = sqlty(&root, &["check", "pkg"], &[]);
    assert_eq!((code, out.as_str()), (0, ""), "{err}");
    std::fs::remove_dir_all(&root).expect("removes");
}

#[test]
fn breaking_runs_in_the_project() {
    let config = (
        "pkg/pyproject.toml",
        "[tool.sqlty]\nschema = \"schema.sql\"\n",
    );
    let files = [
        config,
        ("pkg/schema.sql", "CREATE TABLE users (id INT, bio TEXT);"),
        ("pkg/old.sql", "CREATE TABLE users (id INT);"),
        ("pkg/app/a.py", "q = \"--sql\\nSELECT bio FROM users\"\n"),
        ("other/b.py", "q = \"--sql\\nSELECT nope FROM users\"\n"),
    ];
    let root = project("breaking-project", &files);
    let args = ["breaking", "--project", "pkg", "--against", "pkg/old.sql"];
    let (code, out, err) = sqlty(&root, &args, &[]);
    assert_eq!(code, 1, "{out}{err}");
    assert!(out.starts_with("app/a.py:1: "), "{out}");
    let args = [
        "breaking",
        "--project",
        "missing",
        "--against",
        "pkg/old.sql",
    ];
    let (code, _, err) = sqlty(&root, &args, &[]);
    assert_eq!(
        (code, err.as_str()),
        (2, "sqlty: error: --project missing: not a directory\n")
    );
    std::fs::remove_dir_all(&root).expect("removes");
}

#[test]
fn reads_sources_as_the_python_version_it_resolves() {
    let files = [
        ("pyproject.toml", "[tool.sqlty]\n"),
        ("app/q.py", ""),
        (
            "old/pyproject.toml",
            "[project]\nrequires-python = \">=3.11,<4\"\n[tool.sqlty]\n",
        ),
        ("old/q.py", ""),
        (
            "legacy/pyproject.toml",
            "[project]\nrequires-python = \">=3.8\"\n[tool.sqlty]\n",
        ),
        ("legacy/q.py", ""),
        (".venv/pyvenv.cfg", "version_info = 3.13.1\n"),
    ];
    let root = project("python-version", &files);
    let shown = |args: &[&str]| {
        let (code, out, err) = sqlty(&root, &[&["check", "--show-settings"], args].concat(), &[]);
        assert_eq!(code, 0, "{err}");
        out.lines()
            .find(|line| line.starts_with("python-version"))
            .unwrap_or_default()
            .to_string()
    };
    assert_eq!(shown(&["app"]), "python-version = \"3.13\"  # environment");
    assert_eq!(
        shown(&["old"]),
        "python-version = \"3.12\"  # requires-python"
    );
    assert_eq!(
        shown(&["legacy"]),
        "python-version = \"3.12\"  # requires-python"
    );
    assert_eq!(
        shown(&["--python-version", "3.15", "old"]),
        "python-version = \"3.15\"  # --python-version"
    );
    std::fs::remove_dir_all(&root).expect("removes");
}

#[test]
fn checks_row_types_with_the_standard_library_of_the_python_version() {
    let row = "import annotationlib\nfrom typing import TypedDict\nfrom sqlty import SQL\n\
        class Row(TypedDict):\n    a: annotationlib.Format\n\
        q = SQL[Row](\"--sql\\nSELECT 1::INTEGER AS a\")\n";
    let files = [
        (
            "old/pyproject.toml",
            "[tool.sqlty]\npython-version = \"3.13\"\n",
        ),
        ("old/q.py", row),
        (
            "new/pyproject.toml",
            "[project]\nrequires-python = \">=3.14\"\n[tool.sqlty]\n",
        ),
        ("new/q.py", row),
    ];
    let root = project("stdlib-version", &files);
    let (code, out, err) = sqlty(&root, &["check", "old", "new"], &[]);
    assert_eq!(code, 1, "{err}");
    assert_eq!(
        out,
        "new/q.py:6: [column-type-mismatch] Row.a is annotationlib.Format but query column 'a' infers int\n\
         Found 1 error(s)\n"
    );
    std::fs::remove_dir_all(&root).expect("removes");
}

const OLD_SCHEMA: &str = "CREATE TABLE users (id INT, bio TEXT);\n";
const NEW_SCHEMA: &str = "CREATE TABLE users (id INT, handle TEXT);\n";
const NEW_CODE: &str = "handles = \"--sql\\nSELECT handle FROM users\"\n";
const USERS: &str = "CREATE TABLE users (id INT, bio TEXT);\n";
const EVENTS: &str = "CREATE TABLE events (id INT, at TIMESTAMP);\n";
const INDEX: &str = "SET lock_timeout = '1s';\nCREATE INDEX events_at ON events (at);\n";

const DATABASES: &str = "[tool.sqlty]\nmigrations = \"migrations/\"\n\
    [tool.sqlty.databases.events]\nmigrations = \"events/\"\ninclude = [\"events/**\"]\n";
const MIGRATIONS: (&str, &str) = (
    "pyproject.toml",
    "[tool.sqlty]\nmigrations = \"migrations/\"\n",
);

fn breaking(root: &Path, args: &[&str]) -> (i32, String, String) {
    let args: Vec<&str> = ["breaking"]
        .into_iter()
        .chain(args.iter().copied())
        .collect();
    sqlty(root, &args, &[])
}

fn save_snapshot(root: &Path) {
    let saved = breaking(root, &["--save", "snapshot.json"]);
    assert_eq!(saved, (0, String::new(), String::new()));
}

fn write(root: &Path, path: &str, text: &str) {
    let path = root.join(path);
    std::fs::create_dir_all(path.parent().expect("a parent")).expect("creates");
    std::fs::write(path, text).expect("writes");
}

#[test]
fn a_snapshot_reports_only_what_the_schema_of_the_working_tree_breaks() {
    let config = ("pyproject.toml", "[tool.sqlty]\nschema = \"schema.sql\"\n");
    let files = [config, ("schema.sql", NEW_SCHEMA), ("app/q.py", NEW_CODE)];
    let root = project("snapshot", &files);
    save_snapshot(&root);
    let unchanged = breaking(&root, &["--against", "snapshot.json"]);
    assert_eq!(unchanged, (0, String::new(), NOTE.to_string()));
    write(&root, "schema.sql", OLD_SCHEMA);
    let (code, out, err) = breaking(&root, &["--against", "snapshot.json"]);
    assert_eq!((code, err.as_str()), (1, NOTE));
    assert_eq!(
        out,
        "app/q.py:1: [unknown-column] column `handle` does not exist in `users` \
         (backward: the queries of snapshot.json against the schema of the working tree)\n\
         Found 1 breaking change(s)\n"
    );
    let forward = breaking(
        &root,
        &["--against", "snapshot.json", "--direction", "forward"],
    );
    assert_eq!(forward, (0, String::new(), NOTE.to_string()));
    std::fs::remove_dir_all(&root).expect("removes");
}

#[test]
fn a_snapshot_keeps_the_order_of_the_types() {
    let schema = "CREATE TABLE a (id INT PRIMARY KEY);\n\
                  CREATE TABLE b (a_id INT REFERENCES a);\n\
                  CREATE TABLE c (a_id INT REFERENCES a);\n";
    let config = "[tool.sqlty]\nschema = \"schema.sql\"\n\n[tool.sqlty.types]\n\
                  \"c.a_id\" = \"app.C\"\n\"b.a_id\" = \"app.B\"\n";
    let reversed = "[tool.sqlty]\nschema = \"../schema.sql\"\n\n[tool.sqlty.types]\n\
                    \"b.a_id\" = \"app.B\"\n\"c.a_id\" = \"app.C\"\n";
    let app = "from typing import NewType\n\nB = NewType(\"B\", int)\nC = NewType(\"C\", int)\n";
    let code = "from sqlty import SQL\nimport app\n\n\
                q = SQL[tuple[app.C]](\"--sql\\nSELECT id FROM a\")\n";
    let other = "from sqlty import SQL\nimport app\n\n\
                 q = SQL[tuple[app.B]](\"--sql\\nSELECT id FROM a\")\n";
    let files = [
        ("pyproject.toml", config),
        ("schema.sql", schema),
        ("app.py", app),
        ("q.py", code),
        ("sub/pyproject.toml", reversed),
        ("sub/r.py", other),
    ];
    let root = project("snapshot-types", &files);
    let (found, out, err) = sqlty(&root, &["check"], &[]);
    assert_eq!(found, 0, "{out}{err}");
    save_snapshot(&root);
    let unchanged = breaking(&root, &["--against", "snapshot.json"]);
    assert_eq!(unchanged, (0, String::new(), NOTE.to_string()));
    std::fs::remove_dir_all(&root).expect("removes");
}

#[test]
fn a_snapshot_of_an_earlier_release_keeps_its_types() {
    let schema = "CREATE TABLE users (id INT);\n";
    let config = "[tool.sqlty]\nschema = \"schema.sql\"\ntypes = { INTEGER = \"str\" }\n";
    let code = "from sqlty import SQL\n\nq = SQL[tuple[str]](\"--sql\\nSELECT id FROM users\")\n";
    let files = [
        ("pyproject.toml", config),
        ("schema.sql", schema),
        ("q.py", code),
    ];
    let root = project("snapshot-earlier", &files);
    save_snapshot(&root);
    let saved = std::fs::read_to_string(root.join("snapshot.json")).expect("reads");
    let mut saved: serde_json::Value = serde_json::from_str(&saved).expect("json");
    let mut against = |types: serde_json::Value| {
        saved["schemas"][0]["types"] = types;
        write(&root, "snapshot.json", &saved.to_string());
        breaking(&root, &["--against", "snapshot.json"])
    };
    let earlier = against(serde_json::json!({"INTEGER": "str"}));
    assert_eq!(earlier, (0, String::new(), NOTE.to_string()));
    let (code, _, err) = against(serde_json::json!([["INTEGER"]]));
    assert_eq!(code, 2);
    assert!(err.contains("types"), "{err}");
    std::fs::remove_dir_all(&root).expect("removes");
}

#[test]
fn a_snapshot_binds_a_script_folder_module_for_its_own_folder() {
    let row =
        |kind| format!("from typing import NamedTuple\n\nclass Row(NamedTuple):\n    id: {kind}\n");
    let run = "from helpers import Row\nfrom sqlty import SQL\n\nq = SQL[Row](\"--sql\\nSELECT id FROM users\")\n";
    let (text, int) = (row("str"), row("int"));
    let functions = "[[tool.sqlty.functions]]\nimport-path = \"db.fetch\"\nquery-param = \"sql\"\n";
    for extra in ["", functions] {
        let config = format!("[tool.sqlty]\nschema = \"schema.sql\"\n{extra}");
        let config = ("pyproject.toml", config.as_str());
        let schema = ("schema.sql", "CREATE TABLE users (id INT NOT NULL);");
        let files = [
            config,
            schema,
            ("scripts/run.py", run),
            ("tools/run.py", run),
            ("top.py", run),
        ];
        let root = project("script-folders", &files);
        write(&root, "scripts/helpers.py", &text);
        write(&root, "tools/helpers.py", &int);
        save_snapshot(&root);
        write(
            &root,
            "schema.sql",
            "CREATE TABLE users (id TEXT NOT NULL);",
        );
        write(&root, "tools/helpers.py", &text);
        let (code, out, _) = breaking(&root, &["--against", "snapshot.json"]);
        assert_eq!(code, 1);
        assert_eq!(
            out,
            "tools/run.py:4: [column-type-mismatch] Row.id is int but query column 'id' infers str \
             (backward: the queries of snapshot.json against the schema of the working tree)\n\
             scripts/run.py:4: [column-type-mismatch] Row.id is str but query column 'id' infers int \
             (forward: the queries of the working tree against the schema of snapshot.json)\n\
             tools/run.py:4: [column-type-mismatch] Row.id is str but query column 'id' infers int \
             (forward: the queries of the working tree against the schema of snapshot.json)\n\
             Found 3 breaking change(s)\n"
        );
        std::fs::remove_dir_all(&root).expect("removes");
    }
}

#[test]
fn a_snapshot_binds_a_namespace_package_nested_in_a_script_folder() {
    let row = "from typing import NamedTuple\n\nclass Row(NamedTuple):\n    id: int\n";
    let run = |module| {
        format!("from {module} import Row\nfrom sqlty import SQL\n\nq = SQL[Row](\"--sql\\nSELECT id FROM users\")\n")
    };
    let (nested, regular) = (run("lib.rows"), run("shared.rows"));
    let files = [
        ("pyproject.toml", "[tool.sqlty]\nschema = \"schema.sql\"\n"),
        ("schema.sql", "CREATE TABLE users (id INT NOT NULL);"),
        ("scripts/lib/rows.py", row),
        ("scripts/nested.py", &nested),
        ("scripts/shared/rows.py", row),
        ("scripts/regular.py", &regular),
        ("shared.py", ""),
        ("app/nested.py", &nested),
    ];
    let root = project("nested-script-folders", &files);
    save_snapshot(&root);
    write(
        &root,
        "schema.sql",
        "CREATE TABLE users (id TEXT NOT NULL);",
    );
    write(&root, "scripts/nested.py", "");
    let (code, out, _) = breaking(&root, &["--against", "snapshot.json"]);
    assert_eq!(code, 1);
    assert_eq!(
        out,
        "scripts/nested.py:4: [column-type-mismatch] Row.id is int but query column 'id' infers str \
         (backward: the queries of snapshot.json against the schema of the working tree)\n\
         Found 1 breaking change(s)\n"
    );
    std::fs::remove_dir_all(&root).expect("removes");
}

#[test]
fn a_snapshot_reads_nested_script_folders_from_the_project_that_holds_them() {
    let row =
        |kind| format!("from typing import NamedTuple\n\nclass Row(NamedTuple):\n    id: {kind}\n");
    let (text, number) = (row("str"), row("int"));
    let run = "from shared.rows import Row\nfrom sqlty import SQL\n\nq = SQL[Row](\"--sql\\nSELECT id FROM users\")\n";
    let config = "[tool.sqlty]\nschema = \"schema.sql\"\n";
    let files = [
        ("packages/a/pyproject.toml", config),
        (
            "packages/a/schema.sql",
            "CREATE TABLE users (id INT NOT NULL);",
        ),
        ("packages/a/shared/__init__.py", ""),
        ("packages/a/shared/rows.py", &number),
        ("packages/a/scripts/shared/rows.py", &text),
        ("packages/a/scripts/run.py", run),
        ("packages/b/pyproject.toml", config),
        (
            "packages/b/schema.sql",
            "CREATE TABLE users (id INT NOT NULL);",
        ),
        (
            "packages/b/scripts/shared/api.py",
            "from .rows import Row as Row\n",
        ),
        ("packages/b/scripts/shared/rows.py", &number),
        ("packages/b/scripts/rows.py", &text),
        (
            "packages/b/scripts/run.py",
            &run.replace("shared.rows", "shared.api"),
        ),
    ];
    let root = project("nested-script-projects", &files);
    save_snapshot(&root);
    for package in ["a", "b"] {
        write(
            &root,
            &format!("packages/{package}/schema.sql"),
            "CREATE TABLE users (id TEXT NOT NULL);",
        );
        write(&root, &format!("packages/{package}/scripts/run.py"), "");
    }
    let (_, out, _) = breaking(&root, &["--against", "snapshot.json"]);
    let found = |package| {
        format!(
            "packages/{package}/scripts/run.py:4: [column-type-mismatch] Row.id is int but query column 'id' infers str \
             (backward: the queries of snapshot.json against the schema of the working tree)\n"
        )
    };
    assert_eq!(
        out,
        format!("{}{}Found 2 breaking change(s)\n", found("a"), found("b"))
    );
    std::fs::remove_dir_all(&root).expect("removes");
}

#[test]
fn a_breaking_change_is_reported_in_every_output_format() {
    let config = ("pyproject.toml", "[tool.sqlty]\nschema = \"schema.sql\"\n");
    let files = [config, ("schema.sql", NEW_SCHEMA), ("app/q.py", NEW_CODE)];
    let root = project("breaking-formats", &files);
    save_snapshot(&root);
    let formats: [&[&str]; 5] = [
        &["--output-format", "github"],
        &["--color", "always"],
        &["--output-format", "full"],
        &["--output-format", "gitlab"],
        &["--output-format", "concise"],
    ];
    for format in formats {
        let args = [&["--against", "snapshot.json"][..], format].concat();
        let (code, out, err) = breaking(&root, &args);
        let empty = if format.contains(&"gitlab") { "[]" } else { "" };
        assert_eq!(
            (code, out.trim(), err.as_str()),
            (0, empty, NOTE),
            "no breaking change: {format:?}"
        );
    }
    write(&root, "schema.sql", OLD_SCHEMA);
    let against = ["--against", "snapshot.json"];

    let github = breaking(&root, &[&against[..], formats[0]].concat());
    assert_eq!((github.0, github.2.as_str()), (1, NOTE));
    assert!(
        github.1.starts_with("::error file=app/q.py,line=1"),
        "{}",
        github.1
    );
    assert!(
        github.1.contains("column `handle` does not exist"),
        "{}",
        github.1
    );
    let env = sqlty(
        &root,
        &["breaking", "--against", "snapshot.json"],
        &[("SQLTY_OUTPUT_FORMAT", "github")],
    );
    assert_eq!(env, github);

    let (code, out, err) = breaking(&root, &[&against[..], formats[1]].concat());
    assert_eq!((code, err.as_str()), (1, NOTE));
    assert!(
        out.starts_with("\x1b[1mapp/q.py:1:\x1b[0m \x1b[1m\x1b[31m[unknown-column]\x1b[0m"),
        "{out}"
    );
    assert!(
        out.ends_with("\x1b[1m\x1b[31mFound 1 breaking change(s)\x1b[0m\n"),
        "{out}"
    );

    let full_args = [&against[..], formats[2]].concat();
    let (code, out, err) = breaking(&root, &full_args);
    assert_eq!((code, err.as_str()), (1, NOTE));
    assert_eq!(
        out,
        "app/q.py:1: [unknown-column] column `handle` does not exist in `users` \
         (backward: the queries of snapshot.json against the schema of the working tree)\n \
         --> app/q.py:1:26\n  |\n\
         1 | handles = \"--sql\\nSELECT handle FROM users\"\n  \
         |                          ^^^^^^\n\n\
         Found 1 breaking change(s)\n"
    );
    let colored = breaking(&root, &[&full_args[..], &["--color", "always"]].concat());
    assert!(
        colored.1.contains("\x1b[1m\x1b[31m^^^^^^\x1b[0m"),
        "{}",
        colored.1
    );

    let (code, out, err) = breaking(&root, &[&against[..], formats[3]].concat());
    assert_eq!((code, err.as_str()), (1, NOTE));
    let report: serde_json::Value = serde_json::from_str(&out).expect("JSON");
    std::fs::rename(root.join("snapshot.json"), root.join("base.json")).expect("renames");
    let moved = breaking(
        &root,
        &["--against", "base.json", "--output-format", "gitlab"],
    );
    let moved: serde_json::Value = serde_json::from_str(&moved.1).expect("JSON");
    assert_eq!(moved[0]["fingerprint"], report[0]["fingerprint"]);
    assert_eq!(report[0]["check_name"], "unknown-column");
    assert_eq!(report[0]["severity"], "major");
    assert_eq!(report[0]["location"]["path"], "app/q.py");
    assert!(
        report[0]["description"]
            .as_str()
            .is_some_and(|text| text.contains("(backward: the queries of snapshot.json")),
        "{out}"
    );
    std::fs::remove_dir_all(&root).expect("removes");
}

#[test]
fn a_snapshot_without_a_schema_has_nothing_to_report() {
    let files = [("pyproject.toml", "[tool.sqlty]\n"), ("app/q.py", NEW_CODE)];
    let root = project("schemaless", &files);
    save_snapshot(&root);
    write(&root, "app/new.py", NEW_CODE);
    let found = breaking(&root, &["--against", "snapshot.json"]);
    assert_eq!(found, (0, String::new(), String::new()));
    std::fs::remove_dir_all(&root).expect("removes");
}

#[test]
fn a_snapshot_keeps_the_settings_of_its_files() {
    let config = (
        "pyproject.toml",
        "[tool.sqlty]\nschema = \"schema.sql\"\n[tool.sqlty.rules]\nselect-star = \"ignore\"\n\
         unknown-table = \"ignore\"\n[tool.sqlty.types]\nINT = \"str\"\n\
         [[tool.sqlty.functions]]\nimport-path = \"app.db.fetch\"\nquery-param = \"sql\"\n",
    );
    let helper = (
        "app/db.py",
        "from typing import Annotated\nfrom sqlty import SQL\n\
         def run(q: Annotated[str, SQL]): ...\ndef fetch(sql): ...\n",
    );
    let code = (
        "app/q.py",
        "from app.db import fetch, run\nrun(\"SELECT handle FROM users\")\n\
         fetch(\"SELECT handle FROM users\")\nfetch(\"SELECT id FROM audit\")\n\
         from sqlty import SQL\nn = SQL[tuple[str]](\"--sql\\nSELECT n FROM notes\")\n",
    );
    let notes = "CREATE TABLE notes (n INT NOT NULL);\n";
    let schema = format!("{NEW_SCHEMA}{notes}CREATE TABLE audit (id INT);\n");
    let root = project("settings", &[config, ("schema.sql", &schema), helper, code]);
    save_snapshot(&root);
    write(
        &root,
        "pyproject.toml",
        "[tool.sqlty]\nschema = \"schema.sql\"\n",
    );
    let bigint = "CREATE TABLE notes (n BIGINT NOT NULL);\n";
    write(&root, "schema.sql", &format!("{OLD_SCHEMA}{bigint}"));
    let (code, out, _) = breaking(&root, &["--against", "snapshot.json"]);
    assert_eq!(code, 1, "{out}");
    let found: Vec<&str> = out.lines().map(|line| &line[..9]).collect();
    assert_eq!(
        found,
        ["app/q.py:", "app/q.py:", "app/q.py:", "Found 3 b"],
        "{out}"
    );
    assert!(out.contains("app/q.py:2: [unknown-column]"), "{out}");
    assert!(out.contains("app/q.py:3: [unknown-column]"), "{out}");
    assert!(out.contains("app/q.py:6: ["), "{out}");
    std::fs::remove_dir_all(&root).expect("removes");
}

#[test]
fn a_snapshot_judges_the_migrations_of_databases_it_recorded() {
    let files = [
        ("pyproject.toml", DATABASES),
        ("migrations/0001.sql", USERS),
        ("events/0001.sql", EVENTS),
        ("events/q.py", "x = 1\n"),
        ("app/q.py", "x = 1\n"),
    ];
    let root = project("recorded", &files);
    save_snapshot(&root);
    write(&root, "events/0002.sql", INDEX);
    let (code, out, err) = breaking(&root, &["--against", "snapshot.json"]);
    assert_eq!((code, err.as_str()), (0, ""));
    assert_eq!(out.lines().count(), 2, "{out}");
    assert!(
        out.starts_with("events/0002.sql:2: [missing-concurrently]"),
        "{out}"
    );
    std::fs::remove_dir_all(&root).expect("removes");
}

#[test]
fn a_snapshot_saved_before_databases_were_recorded_knows_the_default_one() {
    let files = [MIGRATIONS, ("migrations/0001.sql", EVENTS)];
    let root = project("unrecorded", &files);
    save_snapshot(&root);
    let path = root.join("snapshot.json");
    let saved = std::fs::read_to_string(&path).expect("reads");
    let mut data: serde_json::Value = serde_json::from_str(&saved).expect("parses");
    let removed = data
        .as_object_mut()
        .and_then(|data| data.remove("databases"));
    assert!(removed.is_some());
    std::fs::write(&path, data.to_string()).expect("writes");
    write(&root, "migrations/0002.sql", INDEX);
    let (code, out, err) = breaking(&root, &["--against", "snapshot.json"]);
    assert_eq!((code, err.as_str()), (0, ""));
    assert!(
        out.starts_with("migrations/0002.sql:2: [missing-concurrently]"),
        "{out}"
    );
    write(&root, "pyproject.toml", DATABASES);
    write(&root, "events/0001.sql", EVENTS);
    write(&root, "events/0002.sql", INDEX);
    let (code, out, err) = breaking(&root, &["--against", "snapshot.json"]);
    assert_eq!((code, err.as_str()), (0, ""));
    assert!(!out.contains("events/"), "{out}");
    std::fs::remove_dir_all(&root).expect("removes");
}

#[test]
fn a_revision_judges_the_migrations_of_each_database() {
    let files = [
        ("pyproject.toml", DATABASES),
        ("migrations/0001.sql", USERS),
        ("events/0001.sql", EVENTS),
        ("events/q.py", "x = 1\n"),
    ];
    let root = project("revision-databases", &files);
    git(&root, &["init", "--quiet"]);
    git(&root, &["add", "."]);
    git(&root, &["commit", "--quiet", "-m", "one"]);
    write(&root, "events/0002.sql", INDEX);
    let (code, out, err) = breaking(&root, &["--against", "HEAD"]);
    assert_eq!((code, err.as_str()), (0, ""));
    assert!(
        out.starts_with("events/0002.sql:2: [missing-concurrently]"),
        "{out}"
    );
    std::fs::remove_dir_all(&root).expect("removes");
}

#[test]
fn a_rule_group_key_turns_on_the_schema_style_rules() {
    let root = project("style", &[MIGRATIONS, ("migrations/0001.sql", USERS)]);
    save_snapshot(&root);
    write(&root, "migrations/0002.sql", EVENTS);
    let quiet = breaking(&root, &["--against", "snapshot.json", "--fix"]);
    assert_eq!(quiet, (0, String::new(), String::new()));
    let style =
        "[tool.sqlty]\nmigrations = \"migrations/\"\n[tool.sqlty.rules]\nschema-style = \"warn\"\n";
    write(&root, "pyproject.toml", style);
    let (code, out, err) = breaking(&root, &["--against", "snapshot.json"]);
    assert_eq!((code, err.as_str()), (0, ""));
    assert!(
        out.starts_with("migrations/0002.sql:1: [prefer-timestamptz]"),
        "{out}"
    );
    std::fs::remove_dir_all(&root).expect("removes");
}

#[test]
fn fix_writes_the_schema_style_fixes_and_reports_the_rest() {
    let style =
        "[tool.sqlty]\nmigrations = \"migrations/\"\n[tool.sqlty.rules]\nschema-style = \"warn\"\n";
    let root = project(
        "style-fix",
        &[("pyproject.toml", style), ("migrations/0001.sql", USERS)],
    );
    save_snapshot(&root);
    let migration = "\u{feff}CREATE TABLE events (id serial, at TIMESTAMP, name VARCHAR(9));\r\n";
    write(&root, "migrations/0002.sql", migration);
    let args = [
        "--against",
        "snapshot.json",
        "--fix",
        "--output-format",
        "full",
    ];
    let (code, out, err) = breaking(&root, &args);
    assert_eq!((code, err.as_str()), (0, "Fixed 1 file(s)\n"), "{out}");
    assert!(
        out.starts_with("migrations/0002.sql:1: [prefer-text]"),
        "{out}"
    );
    assert_eq!(out.matches(": [").count(), 1, "{out}");
    assert!(
        out.contains("(id bigint generated by default as identity, "),
        "{out}"
    );
    let fixed = std::fs::read_to_string(root.join("migrations/0002.sql")).expect("reads");
    assert_eq!(
        fixed,
        "\u{feff}CREATE TABLE events (id bigint generated by default as identity, at TIMESTAMPTZ, name VARCHAR(9));\r\n"
    );
    std::fs::remove_dir_all(&root).expect("removes");
}

#[test]
fn fix_writes_the_lock_fixes_of_every_baseline_once() {
    let config = "[tool.sqlty]\nmigrations = \"migrations/\"\n\
        [tool.sqlty.rules]\nmissing-lock-timeout = { max = \"2s\" }\n";
    let files = [("pyproject.toml", config), ("migrations/0001.sql", USERS)];
    let root = project("lock-fix", &files);
    for name in ["snapshots/a.json", "snapshots/b.json"] {
        write(&root, name, "");
        assert_eq!(breaking(&root, &["--save", name]).0, 0);
    }
    let migration = "CREATE INDEX users_id ON users (id);\n\
        ALTER TABLE users ADD CONSTRAINT positive CHECK (id > 0);\n";
    write(&root, "migrations/0002.sql", migration);
    let args = ["--against", "snapshots", "--fix"];
    let (code, out, err) = breaking(&root, &args);
    assert_eq!((code, err.as_str()), (0, "Fixed 1 file(s)\n"), "{out}");
    let fixed = std::fs::read_to_string(root.join("migrations/0002.sql")).expect("reads");
    assert_eq!(
        fixed,
        "CREATE INDEX CONCURRENTLY users_id ON users (id);\n\
         SET lock_timeout = '2s';\n\
         ALTER TABLE users ADD CONSTRAINT positive CHECK (id > 0) NOT VALID;\n\
         ALTER TABLE users VALIDATE CONSTRAINT positive;\n"
    );
    assert_eq!(breaking(&root, &args), (0, String::new(), String::new()));
    std::fs::remove_dir_all(&root).expect("removes");
}

#[test]
fn fix_uses_the_tables_of_the_migrations_that_stay() {
    let tables = "CREATE TABLE users (id BIGINT PRIMARY KEY);\n\
        CREATE TABLE sessions (user_id BIGINT REFERENCES users (id));\n";
    let root = project("kept-fix", &[MIGRATIONS, ("migrations/0001.sql", tables)]);
    save_snapshot(&root);
    let migration = "SET lock_timeout = '2s';\n\
        CREATE INDEX IF NOT EXISTS i ON sessions (user_id);\n";
    write(&root, "migrations/0002.sql", migration);
    breaking(&root, &["--against", "snapshot.json", "--fix"]);
    let fixed = std::fs::read_to_string(root.join("migrations/0002.sql")).expect("reads");
    assert_eq!(
        fixed,
        "SET lock_timeout = '2s';\n\
         DROP INDEX CONCURRENTLY IF EXISTS i;\n\
         CREATE INDEX CONCURRENTLY i ON sessions (user_id);\n"
    );
    std::fs::remove_dir_all(&root).expect("removes");
}

#[test]
fn a_database_the_baseline_lacks_has_no_migrations_to_judge() {
    let root = project("lacks", &[MIGRATIONS, ("migrations/0001.sql", USERS)]);
    save_snapshot(&root);
    write(&root, "pyproject.toml", DATABASES);
    write(&root, "events/0001.sql", EVENTS);
    write(&root, "events/0002.sql", INDEX);
    let found = breaking(&root, &["--against", "snapshot.json"]);
    assert_eq!(found, (0, String::new(), String::new()));
    std::fs::remove_dir_all(&root).expect("removes");
}

#[test]
fn a_schema_shared_by_two_configurations_is_judged_with_the_files_and_rules_of_both() {
    let jobs = "[tool.sqlty]\nmigrations = \"../migrations/\"\n\
        [tool.sqlty.rules]\nmissing-concurrently = \"error\"\n";
    let files = [
        ("jobs/pyproject.toml", jobs),
        ("jobs/j.py", "x = 1\n"),
        ("migrations/0001.sql", EVENTS),
    ];
    let root = project("siblings", &files);
    save_snapshot(&root);
    write(
        &root,
        "app/pyproject.toml",
        "[tool.sqlty]\nmigrations = \"../migrations/\"\n",
    );
    write(&root, "app/q.py", "x = 1\n");
    write(&root, "migrations/0002.sql", INDEX);
    let (code, out, err) = breaking(&root, &["--against", "snapshot.json"]);
    assert_eq!((code, err.as_str()), (1, ""), "{out}");
    assert_eq!(out.matches("migrations/0002.sql").count(), 1, "{out}");
    std::fs::remove_dir_all(&root).expect("removes");
}

#[test]
fn a_backfill_is_judged_against_the_queries_of_the_head() {
    let files = [
        (
            "pyproject.toml",
            "[tool.sqlty]\nmigrations = \"migrations/\"\nqueries = \"sql/\"\n",
        ),
        ("migrations/0001.sql", USERS),
        (
            "app/q.py",
            "q = \"--sql\\nINSERT INTO users (id, bio) VALUES (1, '')\"\n",
        ),
        (
            "sql/users.sql",
            "-- name: add!\r\nINSERT INTO users (id) VALUES (:id);\r\n",
        ),
        ("other/pyproject.toml", "[tool.sqlty]\n"),
        (
            "other/q.py",
            "q = \"--sql\\nINSERT INTO users (id) VALUES (1)\"\n",
        ),
    ];
    let root = project("writers", &files);
    save_snapshot(&root);
    let backfill = "UPDATE users SET bio = '' WHERE id BETWEEN 1 AND 9;\n";
    write(&root, "migrations/0002.sql", backfill);
    let (code, out, err) = breaking(&root, &["--against", "snapshot.json"]);
    assert_eq!((code, err.as_str()), (0, ""), "{out}");
    let [finding, "Found 1 breaking change(s)"] = out.lines().collect::<Vec<_>>()[..] else {
        panic!("{out}");
    };
    assert!(
        finding.starts_with("migrations/0002.sql:1: [backfill-without-writer]"),
        "{out}"
    );
    assert!(finding.contains("`sql/users.sql:2`"), "{out}");
    std::fs::remove_dir_all(&root).expect("removes");
}

const NOTE: &str = "sqlty: no `migrations` file is configured, so no migration is judged; see https://sqlty.kuncar.dev/guide/breaking-changes/#migrations-that-lock-tables\n";

const DUMPED: &str = "[tool.sqlty]\nschema = \"db/schema/\"\nmigrations = \"db/migrations/\"\n";

#[test]
fn a_split_dump_in_schema_is_not_judged_next_to_migrations() {
    let files = [
        ("pyproject.toml", DUMPED),
        ("db/schema/users.sql", USERS),
        ("db/migrations/0001.sql", USERS),
    ];
    let root = project("split-dump", &files);
    save_snapshot(&root);
    let dumped = format!("{USERS}CREATE INDEX users_bio ON public.users USING btree (bio);\n");
    write(&root, "db/schema/users.sql", &dumped);
    let concurrently = "CREATE INDEX CONCURRENTLY users_bio ON users (bio);\n";
    write(&root, "db/migrations/0002.sql", concurrently);
    let found = breaking(&root, &["--against", "snapshot.json"]);
    assert_eq!(found, (0, String::new(), String::new()));
    std::fs::remove_dir_all(&root).expect("removes");
}

#[test]
fn new_migrations_are_judged_without_the_schema() {
    let files = [
        ("pyproject.toml", DUMPED),
        ("db/schema/users.sql", USERS),
        (
            "db/schema/index.sql",
            "CREATE INDEX users_bio ON users (bio);\n",
        ),
        ("db/migrations/0005.sql", "SELECT 1;\n"),
    ];
    let root = project("recent-only", &files);
    save_snapshot(&root);
    let migration = format!(
        "SET lock_timeout = '1s';\nCREATE INDEX users_bio ON users (bio);\n{EVENTS}CREATE INDEX events_at ON events (at);\n"
    );
    write(&root, "db/migrations/0006.sql", &migration);
    let (code, out, err) = breaking(&root, &["--against", "snapshot.json"]);
    assert_eq!((code, err.as_str()), (0, ""), "{out}");
    assert!(
        out.starts_with("db/migrations/0006.sql:2: [missing-concurrently]"),
        "{out}"
    );
    assert!(!out.contains("0006.sql:4:"), "{out}");
    std::fs::remove_dir_all(&root).expect("removes");
}

#[test]
fn a_down_section_is_not_judged() {
    let goose = "-- +goose Up\nSELECT 1;\n-- +goose Down\nSELECT 2;\n";
    let files = [
        MIGRATIONS,
        ("migrations/0001_users.sql", USERS),
        ("migrations/0002_bio.sql", goose),
    ];
    let root = project("down-section", &files);
    save_snapshot(&root);
    let index = "CREATE INDEX users_bio ON users (bio);";
    write(
        &root,
        "migrations/0003_goose.sql",
        &format!("-- +goose Up\nSELECT 3;\n-- +goose Down\n{index}\n"),
    );
    write(
        &root,
        "migrations/0004_dbmate.sql",
        &format!("-- migrate:up\nSELECT 4;\n-- migrate:down\n{index}\n"),
    );
    let found = breaking(&root, &["--against", "snapshot.json"]);
    assert_eq!(found, (0, String::new(), String::new()));
    write(
        &root,
        "migrations/0005_goose.sql",
        &format!("-- +goose Up\n{index}\n-- +goose Down\nSELECT 5;\n"),
    );
    let (_, out, _) = breaking(&root, &["--against", "snapshot.json"]);
    assert!(
        out.starts_with("migrations/0005_goose.sql:2: [missing-concurrently]"),
        "{out}"
    );
    std::fs::remove_dir_all(&root).expect("removes");
}

#[test]
fn a_database_takes_its_own_migration_tool() {
    let config = "[tool.sqlty]\nmigrations = \"app/\"\nmigration-tool = \"sqlx\"\n\
                  [tool.sqlty.databases.events]\nmigrations = \"events/\"\n\
                  migration-tool = \"golang-migrate\"\n";
    let files = [
        ("pyproject.toml", config),
        ("app/0001.sql", USERS),
        ("events/0001.sql", EVENTS),
    ];
    let root = project("migration-tool", &files);
    save_snapshot(&root);
    let index = |table: &str, column: &str| {
        format!("SET lock_timeout = '1s';\nCREATE INDEX CONCURRENTLY i ON {table} ({column});\n")
    };
    write(&root, "app/0002.sql", &index("users", "bio"));
    write(&root, "events/0002.sql", &index("events", "at"));
    let (_, out, _) = breaking(&root, &["--against", "snapshot.json"]);
    assert!(
        out.contains("app/0002.sql:2: [concurrently-in-transaction]"),
        "{out}"
    );
    assert!(
        out.contains("sqlx runs this file in a transaction"),
        "{out}"
    );
    assert!(
        out.contains("golang-migrate sends this file as one query"),
        "{out}"
    );
    std::fs::remove_dir_all(&root).expect("removes");
}

#[test]
fn a_schema_without_migrations_is_never_judged() {
    let config = ("pyproject.toml", "[tool.sqlty]\nschema = \"db/\"\n");
    let root = project("schema-only", &[config, ("db/users.sql", USERS)]);
    save_snapshot(&root);
    write(
        &root,
        "db/index.sql",
        "CREATE INDEX users_bio ON users (bio);\n",
    );
    let found = breaking(&root, &["--against", "snapshot.json"]);
    assert_eq!(found, (0, String::new(), NOTE.to_string()));
    let quiet = breaking(&root, &["--against", "snapshot.json", "--quiet"]);
    assert_eq!(quiet, (0, String::new(), String::new()));
    std::fs::remove_dir_all(&root).expect("removes");
}

#[test]
fn migrations_of_another_dialect_are_not_judged() {
    for (dialect, reported) in [
        ("postgres", true),
        ("cockroachdb", false),
        ("mariadb", false),
    ] {
        let config = format!("[tool.sqlty]\ndialect = \"{dialect}\"\nmigrations = \"m/\"\n");
        let files = [("pyproject.toml", config.as_str()), ("m/0001.sql", USERS)];
        let root = project(&format!("migrations-{dialect}"), &files);
        save_snapshot(&root);
        write(
            &root,
            "m/0002.sql",
            "SET lock_timeout = '1s';\nCREATE INDEX users_bio ON users (bio);\n",
        );
        let (_, out, _) = breaking(&root, &["--against", "snapshot.json"]);
        assert_eq!(out.contains("[missing-concurrently]"), reported, "{out}");
        assert_eq!(out.is_empty(), !reported, "{out}");
        std::fs::remove_dir_all(&root).expect("removes");
    }
}

#[test]
fn a_snapshot_without_migrations_judges_none() {
    let config = ("pyproject.toml", "[tool.sqlty]\nschema = \"db/\"\n");
    let root = project("snapshot-schema-only", &[config, ("db/users.sql", USERS)]);
    save_snapshot(&root);
    write(
        &root,
        "pyproject.toml",
        "[tool.sqlty]\nschema = \"db/\"\nmigrations = \"m/\"\n",
    );
    write(
        &root,
        "m/0001.sql",
        "SET lock_timeout = '1s';\nCREATE INDEX users_bio ON users (bio);\n",
    );
    let found = breaking(&root, &["--against", "snapshot.json"]);
    assert_eq!(found, (0, String::new(), String::new()));
    std::fs::remove_dir_all(&root).expect("removes");
}

#[test]
fn a_schema_file_baseline_judges_no_migration() {
    let files = [
        MIGRATIONS,
        ("migrations/0001.sql", USERS),
        (
            "migrations/0002.sql",
            "CREATE INDEX users_bio ON users (bio);\n",
        ),
        ("old.sql", USERS),
    ];
    let root = project("schema-file-baseline", &files);
    let (code, out, _) = breaking(&root, &["--against", "old.sql"]);
    assert_eq!((code, out.as_str()), (0, ""));
    std::fs::remove_dir_all(&root).expect("removes");
}

#[test]
fn migrations_are_judged_instead_of_the_schema() {
    let config = "[tool.sqlty]\nschema = \"schema/\"\nmigrations = \"migrations/\"\n";
    let files = [
        ("pyproject.toml", config),
        (
            "schema/users.sql",
            "CREATE TABLE users (id INT, bio TEXT, note TEXT);\n",
        ),
        ("schema/events.sql", EVENTS),
        ("migrations/0001.sql", USERS),
        ("migrations/0002.sql", EVENTS),
        ("app/q.py", "q = \"--sql\\nSELECT note FROM users\"\n"),
    ];
    let root = project("migrations-key", &files);
    assert_eq!(sqlty(&root, &["check"], &[]).0, 0);
    save_snapshot(&root);
    write(&root, "migrations/0003.sql", INDEX);
    let index = "CREATE INDEX events_at ON events (at);\n";
    write(&root, "schema/events.sql", &format!("{EVENTS}{index}"));
    let (code, out, err) = breaking(&root, &["--against", "snapshot.json"]);
    assert_eq!((code, err.as_str()), (0, ""), "{out}");
    assert!(
        out.starts_with("migrations/0003.sql:2: [missing-concurrently]"),
        "{out}"
    );
    assert!(!out.contains("schema/"), "{out}");
    let none = "[tool.sqlty]\nschema = \"schema/\"\nmigrations = \"none/\"\n";
    write(&root, "pyproject.toml", none);
    let (code, out, _) = breaking(&root, &["--against", "snapshot.json"]);
    assert_eq!(code, 0, "{out}");
    assert!(!out.contains(".sql:"), "{out}");
    std::fs::remove_dir_all(&root).expect("removes");
}

#[test]
fn a_database_with_its_own_migrations_judges_no_inherited_ones() {
    let config = "[tool.sqlty]\nschema = \"state/\"\nmigrations = \"migrations/\"\n\
        [tool.sqlty.databases.events]\nmigrations = \"events/\"\ninclude = [\"events/**\"]\n";
    let files = [
        ("pyproject.toml", config),
        ("state/users.sql", USERS),
        ("migrations/0001.sql", USERS),
        ("events/0001.sql", EVENTS),
        ("events/q.py", "x = 1\n"),
    ];
    let root = project("database-migrations", &files);
    save_snapshot(&root);
    write(&root, "events/0002.sql", INDEX);
    let (code, out, err) = breaking(&root, &["--against", "snapshot.json"]);
    assert_eq!((code, err.as_str()), (0, ""), "{out}");
    assert!(
        out.starts_with("events/0002.sql:2: [missing-concurrently]"),
        "{out}"
    );
    std::fs::remove_dir_all(&root).expect("removes");
}

#[test]
fn migrations_are_judged_against_those_of_the_baseline() {
    let files = [
        MIGRATIONS,
        ("migrations/0001.sql", EVENTS),
        ("migrations/0002.sql", INDEX),
    ];
    let root = project("judged", &files);
    save_snapshot(&root);
    let same = breaking(&root, &["--against", "snapshot.json"]);
    assert_eq!(same, (0, String::new(), String::new()));
    std::fs::remove_file(root.join("migrations/0002.sql")).expect("removes");
    save_snapshot(&root);
    write(&root, "migrations/0002.sql", INDEX);
    let (code, out, _) = breaking(&root, &["--against", "snapshot.json"]);
    assert_eq!(code, 0, "{out}");
    assert!(
        out.contains("migrations/0002.sql:2: [missing-concurrently]"),
        "{out}"
    );
    std::fs::remove_dir_all(&root).expect("removes");
}

#[test]
fn a_snapshot_names_the_query_format_of_its_files() {
    for format in ["auto", "aiosql", "sqlc", "pugsql", "pgtyped", "file"] {
        let config =
            format!("[tool.sqlty]\nschema = \"schema.sql\"\nquery-format = \"{format}\"\n");
        let root = project(&format!("format-{format}"), &[("schema.sql", NEW_SCHEMA)]);
        write(&root, "pyproject.toml", &config);
        write(&root, "app.py", NEW_CODE);
        save_snapshot(&root);
        let saved = std::fs::read_to_string(root.join("snapshot.json")).expect("reads");
        let saved: serde_json::Value = serde_json::from_str(&saved).expect("parses");
        assert_eq!(saved["settings"][0]["query_format"], format);
        std::fs::remove_dir_all(&root).expect("removes");
    }
}

#[test]
fn rejects_a_snapshot_that_is_not_json() {
    let root = project("broken", &[("broken.json", "{")]);
    let (code, out, err) = breaking(&root, &["--against", "broken.json"]);
    assert_eq!((code, out.as_str()), (2, ""));
    assert!(
        err.starts_with("sqlty: error: broken.json is not a sqlty snapshot: EOF"),
        "{err}"
    );
    std::fs::remove_dir_all(&root).expect("removes");
}

#[test]
fn rejects_a_snapshot_of_another_shape() {
    let root = project("shapes", &[]);
    let file = r#""files":{"a.py":{"settings":9}}"#;
    for (body, why) in [
        (r#""schemas":{}"#, "invalid schemas"),
        (
            r#""schemas":[{"sql":"","dialect":"nope"}]"#,
            "invalid dialect",
        ),
        (r#""schemas":[],"settings":{}"#, "invalid settings"),
        (
            r#""schemas":[],"settings":[{"dialect":"postgres","schema":3}]"#,
            "invalid schema index",
        ),
        (
            r#""schemas":[],"settings":[{"dialect":"postgres","rules":{"nope":"error"}}]"#,
            "nope",
        ),
        (
            r#""schemas":[],"settings":[],"directories":[]"#,
            "invalid directories",
        ),
        (
            &format!(r#""schemas":[],"settings":[],"directories":{{}},{file}"#),
            "invalid settings index",
        ),
        (
            r#""schemas":[],"settings":[],"directories":{},"databases":[]"#,
            "invalid databases",
        ),
        (
            r#""schemas":[],"settings":[],"directories":{},"databases":{".":[]}"#,
            "invalid databases",
        ),
        (
            r#""schemas":[],"settings":[],"directories":{},"databases":{".":{"default":0}}"#,
            "invalid schema index",
        ),
    ] {
        write(&root, "s.json", &format!(r#"{{"sqlty":1,{body}}}"#));
        let (code, _, err) = breaking(&root, &["--against", "s.json"]);
        assert_eq!(code, 2, "{body}: {err}");
        assert!(err.contains(why), "{body}: {err}");
    }
    std::fs::remove_dir_all(&root).expect("removes");
}

#[cfg(unix)]
#[test]
fn names_why_git_did_not_start() {
    let root = project("no-git", &[("bin/git", ""), MIGRATIONS]);
    let bin = root.join("bin");
    let (code, _, err) = sqlty(
        &root,
        &["breaking", "--against", "main"],
        &[("PATH", bin.to_str().expect("UTF-8"))],
    );
    assert_eq!(code, 2);
    assert_eq!(err, "sqlty: error: git: Permission denied (os error 13)\n");
    std::fs::remove_dir_all(&root).expect("removes");
}

fn git(root: &Path, args: &[&str]) {
    let config = [
        "-c",
        "user.name=t",
        "-c",
        "user.email=t@t",
        "-c",
        "commit.gpgsign=false",
    ];
    let status = Command::new("git")
        .args(config)
        .args(args)
        .current_dir(root)
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .env("GIT_CONFIG_SYSTEM", "/dev/null")
        .status()
        .expect("runs git");
    assert!(status.success(), "git {args:?}");
}

#[test]
fn names_a_revision_the_repository_lacks() {
    let root = project("no-revision", &[MIGRATIONS]);
    git(&root, &["init", "--quiet"]);
    let (code, _, err) = breaking(&root, &["--against", "nope"]);
    assert_eq!(code, 2);
    assert_eq!(err, "sqlty: error: unknown revision 'nope'\n");
    std::fs::remove_dir_all(&root).expect("removes");
}

#[test]
fn checks_out_the_schema_a_configuration_reaches_outside_its_directory() {
    let config = (
        "app/pyproject.toml",
        "[tool.sqlty]\nschema = \"../db/schema.sql\"\n",
    );
    let files = [
        config,
        ("db/schema.sql", NEW_SCHEMA),
        ("app/q.py", NEW_CODE),
    ];
    let root = project("outside", &files);
    git(&root, &["init", "--quiet"]);
    git(&root, &["add", "."]);
    git(&root, &["commit", "--quiet", "-m", "one"]);
    write(&root, "db/schema.sql", OLD_SCHEMA);
    let (code, out, err) = breaking(&root, &["--against", "HEAD", "app"]);
    assert_eq!((code, err.as_str()), (1, NOTE));
    assert!(
        out.contains("app/q.py:1: [unknown-column] column `handle`"),
        "{out}"
    );
    let same = breaking(&root, &["--against", "HEAD", "--head", "HEAD", "app"]);
    assert_eq!(same, (0, String::new(), NOTE.to_string()));
    std::fs::remove_dir_all(&root).expect("removes");
}

fn serve(root: &Path, requests: &[String], wanted: &str) -> (Vec<String>, i32) {
    serve_steps(root, &[(requests, wanted)])
}

fn serve_steps(root: &Path, steps: &[(&[String], &str)]) -> (Vec<String>, i32) {
    use std::io::{BufRead, BufReader, Read, Write};
    use std::process::Stdio;

    let mut server = Command::new(env!("CARGO_BIN_EXE_sqlty"))
        .arg("server")
        .current_dir(root)
        .env_remove("VIRTUAL_ENV")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .expect("starts");
    let mut input = server.stdin.take().expect("piped");
    let send = |input: &mut std::process::ChildStdin, body: &str| {
        write!(input, "Content-Length: {}\r\n\r\n{body}", body.len()).expect("sends");
    };
    let mut output = BufReader::new(server.stdout.take().expect("piped"));
    let mut messages = Vec::new();
    for (requests, wanted) in steps {
        for request in *requests {
            send(&mut input, request);
        }
        loop {
            let mut header = String::new();
            let mut length = 0;
            while header != "\r\n" {
                header.clear();
                output.read_line(&mut header).expect("reads");
                if let Some(value) = header.strip_prefix("Content-Length: ") {
                    length = value.trim().parse().expect("a length");
                }
            }
            let mut body = vec![0; length];
            output.read_exact(&mut body).expect("reads");
            messages.push(String::from_utf8(body).expect("UTF-8"));
            if messages
                .last()
                .is_some_and(|message| message.contains(wanted))
            {
                break;
            }
        }
    }
    send(
        &mut input,
        r#"{"jsonrpc":"2.0","id":2,"method":"shutdown"}"#,
    );
    send(&mut input, r#"{"jsonrpc":"2.0","method":"exit"}"#);
    let code = server.wait().expect("exits").code().expect("a code");
    (messages, code)
}

fn initialize(root: &Path, options: &str) -> String {
    format!(
        r#"{{"jsonrpc":"2.0","id":1,"method":"initialize","params":{{"capabilities":{{}},"rootUri":"file://{}","initializationOptions":{options}}}}}"#,
        root.display()
    )
}

#[test]
fn serves_the_language_server() {
    let config = (
        "pyproject.toml",
        "[tool.sqlty]\nschema = [\"schema.sql\", \"none/*.sql\"]\n",
    );
    let root = project("server", &[config, SCHEMA, QUERIES]);
    let root = root.canonicalize().expect("exists");
    let open = format!(
        r#"{{"jsonrpc":"2.0","method":"textDocument/didOpen","params":{{"textDocument":{{"uri":"file://{}/app/a.py","languageId":"python","version":1,"text":{:?}}}}}}}"#,
        root.display(),
        QUERIES.1
    );
    let initialized = r#"{"jsonrpc":"2.0","method":"initialized","params":{}}"#.to_string();
    let (messages, code) = serve(
        &root,
        &[initialize(&root, "null"), initialized.clone(), open.clone()],
        "unknown-column",
    );
    assert_eq!(code, 0);
    assert!(messages
        .last()
        .is_some_and(|message| message.contains("publishDiagnostics")));
    let actions = format!(
        r#"{{"jsonrpc":"2.0","id":3,"method":"textDocument/codeAction","params":{{"textDocument":{{"uri":"file://{}/app/a.py"}},"range":{{"start":{{"line":0,"character":0}},"end":{{"line":0,"character":0}}}},"context":{{"diagnostics":[],"only":["source.fixAll.sqlty","source.format.sqlty","source.rewrite.sqlty","source.strip.sqlty"]}}}}}}"#,
        root.display()
    );
    let (messages, code) = serve(
        &root,
        &[
            initialize(&root, "null"),
            initialized.clone(),
            open.clone(),
            actions,
        ],
        r#""id":3"#,
    );
    assert_eq!(code, 0);
    let answer = messages.last().expect("an answer");
    for (title, changes) in [
        ("sqlty: fix all", true),
        ("sqlty: rewrite", true),
        ("sqlty: format", false),
        ("sqlty: strip", false),
    ] {
        assert_eq!(answer.contains(title), changes, "{title}: {answer}");
    }
    let baseline = r#"{"breaking":{"against":"main"}}"#;
    let (messages, code) = serve(
        &root,
        &[initialize(&root, baseline), initialized, open],
        "sqlty.breaking.against: main does not exist",
    );
    assert_eq!(code, 0);
    assert!(messages
        .last()
        .is_some_and(|message| message.contains("showMessage")));
    std::fs::remove_dir_all(&root).expect("removes");
}

#[test]
fn sends_related_locations_as_related_information() {
    let config = ("pyproject.toml", "[tool.sqlty]\nschema = \"schema.sql\"\n");
    let schema = (
        "schema.sql",
        "CREATE TABLE users (id INT NOT NULL); CREATE TABLE orders (id INT NOT NULL);",
    );
    let query = (
        "app/a.py",
        "from sqlty import SQL\nq = SQL[tuple[int]](\"--sql\\nSELECT id FROM users, orders\")\n",
    );
    let root = project("related", &[config, schema, query]);
    let root = root.canonicalize().expect("exists");
    let open = format!(
        r#"{{"jsonrpc":"2.0","method":"textDocument/didOpen","params":{{"textDocument":{{"uri":"file://{}/app/a.py","languageId":"python","version":1,"text":{:?}}}}}}}"#,
        root.display(),
        query.1
    );
    let initialized = r#"{"jsonrpc":"2.0","method":"initialized","params":{}}"#.to_string();
    let (messages, code) = serve(
        &root,
        &[initialize(&root, "null"), initialized, open],
        "ambiguous-column",
    );
    assert_eq!(code, 0);
    let published = messages.last().expect("diagnostics");
    let related = format!(
        r#""relatedInformation":[{{"location":{{"uri":"file://{0}/app/a.py","range":{{"start":{{"line":1,"character":43}},"end":{{"line":1,"character":48}}}}}},"message":"column `id` is here"}},{{"location":{{"uri":"file://{0}/app/a.py","range":{{"start":{{"line":1,"character":50}},"end":{{"line":1,"character":56}}}}}},"message":"column `id` is here"}}]"#,
        root.display()
    );
    assert!(published.contains(&related), "{published}");
    let (code, sarif, _) = sqlty(&root, &["check", "--output-format", "sarif"], &[]);
    assert_eq!(code, 1);
    let located = r#""relatedLocations": [
            {
              "physicalLocation": {
                "artifactLocation": {
                  "uri": "app/a.py"
                },
                "region": {
                  "startLine": 2,
                  "startColumn": 44,
                  "endLine": 2,
                  "endColumn": 49
                }
              },
              "message": {
                "text": "column `id` is here"
              }
            },"#;
    assert!(sarif.contains(located), "{sarif}");
    std::fs::remove_dir_all(&root).expect("removes");
}

#[test]
fn reports_a_server_without_a_client() {
    let root = project("no-client", &[]);
    let (code, out, err) = sqlty(&root, &["server"], &[]);
    assert_eq!((code, out.as_str()), (2, ""));
    assert!(err.starts_with("sqlty: error: "), "{err}");
    std::fs::remove_dir_all(&root).expect("removes");
}

#[test]
fn fades_an_unused_cte() {
    let file = (
        "app/a.py",
        "from sqlty import SQL\n\nq = SQL[tuple[int]](\"--sql\\nWITH unused AS (SELECT 1) SELECT 2\")\n",
    );
    let root = project("unused-cte", &[("pyproject.toml", "[tool.sqlty]\n"), file]);
    let root = root.canonicalize().expect("exists");
    let open = format!(
        r#"{{"jsonrpc":"2.0","method":"textDocument/didOpen","params":{{"textDocument":{{"uri":"file://{}/app/a.py","languageId":"python","version":1,"text":{:?}}}}}}}"#,
        root.display(),
        file.1
    );
    let initialized = r#"{"jsonrpc":"2.0","method":"initialized","params":{}}"#.to_string();
    let (messages, code) = serve(
        &root,
        &[initialize(&root, "null"), initialized, open],
        "unused-cte",
    );
    assert_eq!(code, 0);
    let published = messages.last().expect("diagnostics");
    assert!(published.contains(r#""tags":[1]"#), "{published}");
    std::fs::remove_dir_all(&root).expect("removes");
}

const IGNORED_CODE: &str = "from sqlty import SQL\n\
    \n\
    one = SQL[tuple[str]](\"--sql\\nSELECT id FROM users\")\n\
    two = SQL[tuple[int]](\"--sql\\nSELECT nope FROM users\")  # sqlty: ignore[unknown-column]\n\
    three = SQL[tuple[int]](\"--sql\\nSELECT * FROM users\")  # noqa: E501\n\
    many = SQL[tuple[int]](\"\"\"--sql\n\
    SELECT nope FROM users\"\"\")\n\
    long = SQL[tuple[int]](\"--sql\\nSELECT nope \" \\\n    \"FROM users\")\n";

#[test]
fn adds_an_ignore_comment_for_every_diagnostic_it_can() {
    let config = (
        "pyproject.toml",
        "[tool.sqlty]\nschema = \"db/\"\nqueries = [\"sql/\"]\n\n\
         [tool.sqlty.rules]\nunused-ignore = \"warn\"\ntenant-scope = \"warn\"\n",
    );
    let files = [
        config,
        ("db/001.sql", "CREATE TABLE users (id INT NOT NULL);\n"),
        (
            "db/002.sql",
            "ALTER TABLE users ENABLE ROW LEVEL SECURITY;\r\n\
             CREATE POLICY t ON users USING (id = current_setting('app.user')::int);\r\n",
        ),
        (
            "sql/users.sql",
            "-- name: broken\nSELECT nope FROM users; -- note\n",
        ),
        (
            "app/q.py",
            &format!("\u{feff}{}", IGNORED_CODE.replace('\n', "\r\n")),
        ),
    ];
    let root = project("add-ignore", &files);
    let (code, out, err) = sqlty(&root, &["check", "--add-ignore"], &[]);
    assert_eq!(code, 1, "{out}{err}");
    assert_eq!(
        err,
        "app/q.py:6: no ignore comment fits here (the line ends inside a string or continues); not suppressed\n\
         app/q.py:8: no ignore comment fits here (the line ends inside a string or continues); not suppressed\n"
    );
    assert_eq!(
        out,
        "Added 5 ignore comment(s) in 3 file(s)\n\
         app/q.py:6: [tenant-scope] `users` is read without `users.id = <parameter>`\n\
         app/q.py:6: [unknown-column] column `nope` does not exist in `users`\n\
         app/q.py:8: [tenant-scope] `users` is read without `users.id = <parameter>`\n\
         app/q.py:8: [unknown-column] column `nope` does not exist in `users`\n\
         Found 2 error(s), 2 warning(s)\n"
    );
    let read = |path: &str| std::fs::read_to_string(root.join(path)).expect("reads");
    let expected = IGNORED_CODE
        .replace(
            "FROM users\")\ntwo",
            "FROM users\")  # sqlty: ignore[narrow-type, tenant-scope]\ntwo",
        )
        .replace(
            "ignore[unknown-column]",
            "ignore[tenant-scope, unknown-column]",
        )
        .replace(
            "  # noqa",
            "  # sqlty: ignore[select-star, tenant-scope]  # noqa",
        );
    assert_eq!(
        read("app/q.py"),
        format!("\u{feff}{}", expected.replace('\n', "\r\n"))
    );
    assert_eq!(
        read("sql/users.sql"),
        "-- name: broken\nSELECT nope FROM users; -- note  -- sqlty: ignore[tenant-scope, unknown-column]\n"
    );
    assert!(read("db/002.sql").starts_with(
        "ALTER TABLE users ENABLE ROW LEVEL SECURITY;  -- sqlty: ignore[tenant-policy]\r\n"
    ));
    let (code, out, _) = sqlty(&root, &["check", "--add-ignore", "-q"], &[]);
    assert_eq!((code, out.as_str()), (1, ""));
    assert_eq!(read("sql/users.sql").matches("sqlty: ignore").count(), 1);
    write(&root, "app/s.py", "s = 1  # sqlty: ignore[select-star]\n");
    let json = [
        "check",
        "--add-ignore",
        "--output-format",
        "json",
        "app/s.py",
    ];
    let (code, out, err) = sqlty(&root, &json, &[]);
    assert_eq!(
        (code, err.as_str()),
        (0, "Added 0 ignore comment(s) in 0 file(s)\n")
    );
    assert!(out.contains("\"rule\": \"unused-ignore\""), "{out}");
    assert_eq!(read("app/s.py"), "s = 1  # sqlty: ignore[select-star]\n");
    std::fs::remove_dir_all(&root).expect("removes");
}

#[test]
fn reports_only_the_diagnostics_the_baseline_does_not_hold() {
    let config = (
        "pyproject.toml",
        "[tool.sqlty]\nschema = \"schema.sql\"\nbaseline = \"sqlty-baseline.json\"\n",
    );
    let bad = "q = \"--sql\\nSELECT nope FROM users\"\n";
    let root = project("baseline", &[config, SCHEMA, ("app/a.py", &bad.repeat(2))]);
    let (code, out, err) = sqlty(&root, &["check", "--update-baseline", "-q"], &[]);
    assert_eq!((code, out.as_str(), err.as_str()), (0, "", ""));
    let check = |expected: &str| {
        let (_, out, _) = sqlty(&root, &["check", "--output-format", "concise"], &[]);
        assert_eq!(out, expected);
    };
    write(
        &root,
        "app/a.py",
        &format!("x = 1\n\nif x:\n    {bad}{bad}"),
    );
    check("");
    write(&root, "app/a.py", &format!("{bad}{bad}{bad}"));
    check(
        "app/a.py:3: [unknown-column] column `nope` does not exist in `users`\nFound 1 error(s)\n",
    );
    write(&root, "app/a.py", bad);
    check("");
    write(
        &root,
        "app/a.py",
        &format!("{}  # sqlty: ignore[unknown-column]\n{bad}", bad.trim_end()),
    );
    check("");
    let (code, out, _) = sqlty(&root, &["check", "--update-baseline"], &[]);
    assert_eq!(
        (code, out.as_str()),
        (0, "Wrote 1 diagnostic(s) to sqlty-baseline.json\n")
    );
    write(&root, "app/a.py", &bad.repeat(2));
    check(
        "app/a.py:2: [unknown-column] column `nope` does not exist in `users`\nFound 1 error(s)\n",
    );
    std::fs::rename(root.join("app/a.py"), root.join("app/b.py")).expect("renames");
    check(
        "app/b.py:1: [unknown-column] column `nope` does not exist in `users`\n\
         app/b.py:2: [unknown-column] column `nope` does not exist in `users`\n\
         Found 2 error(s)\n",
    );
    let name = root.file_name().expect("a name").to_string_lossy();
    for path in [
        "./sqlty-baseline.json",
        &format!("../{name}/sqlty-baseline.json"),
    ] {
        let (code, out, _) = sqlty(&root, &["check", "--baseline", path, "app/b.py"], &[]);
        assert_eq!(code, 1, "{path}");
        assert!(
            out.starts_with("app/b.py:1: [unknown-column]"),
            "{path}: {out}"
        );
    }
    write(&root, "sqlty-baseline.json", "[]");
    let (code, _, err) = sqlty(&root, &["check"], &[]);
    assert_eq!(code, 2);
    assert!(
        err.starts_with("sqlty: error: baseline sqlty-baseline.json is not a sqlty baseline: "),
        "{err}"
    );
    std::fs::remove_dir_all(&root).expect("removes");
}

#[test]
fn checks_the_open_files_against_the_baseline_of_the_editor() {
    let config = (
        "svc/pyproject.toml",
        "[tool.sqlty]\nschema = \"schema.sql\"\n",
    );
    let old = "bios = \"--sql\\nSELECT bio FROM users\"\n";
    let files = [
        config,
        ("svc/schema.sql", OLD_SCHEMA),
        ("svc/base.sql", OLD_SCHEMA),
        ("svc/app/old.py", old),
        ("svc/app/moved.py", old),
        ("svc/app/gone.py", old),
    ];
    let root = project("server-baseline", &files);
    let root = root.canonicalize().expect("exists");
    git(&root, &["init", "--quiet"]);
    git(&root, &["add", "."]);
    git(&root, &["commit", "--quiet", "-m", "one"]);
    write(&root, "svc/schema.sql", NEW_SCHEMA);
    let moved = format!("{NEW_CODE}{old}");
    write(&root, "svc/app/moved.py", &moved);
    std::fs::remove_file(root.join("svc/app/gone.py")).expect("removes");
    let open = |path: &str, text: &str| {
        format!(
            r#"{{"jsonrpc":"2.0","method":"textDocument/didOpen","params":{{"textDocument":{{"uri":"file://{}/svc/{path}","languageId":"python","version":1,"text":{text:?}}}}}}}"#,
            root.display()
        )
    };
    let initialized = r#"{"jsonrpc":"2.0","method":"initialized","params":{}}"#.to_string();
    let serve_with = |at: &Path, breaking: &str, opened: &str, wanted: &str| {
        let options = format!(r#"{{"breaking":{breaking}}}"#);
        let requests = [
            initialize(at, &options),
            initialized.clone(),
            opened.to_string(),
        ];
        let changed = format!(
            r#"{{"jsonrpc":"2.0","method":"workspace/didChangeWatchedFiles","params":{{"changes":[{{"uri":"file://{}/svc/pyproject.toml","type":2}}]}}}}"#,
            root.display()
        );
        let steps: [(&[String], &str); 2] = [(&requests, wanted), (&[changed], wanted)];
        let (messages, code) = serve_steps(at, &steps);
        assert_eq!(code, 0);
        messages.join("\n")
    };
    let (svc, moved) = (root.join("svc"), open("app/moved.py", &moved));
    let both = serve_with(&svc, r#"{"against":"HEAD"}"#, &moved, "schema of HEAD");
    for wanted in [
        "column `bio` does not exist in `users` (in the code of HEAD)",
        "column `bio` does not exist in `users` (in the code of HEAD, line 1)",
        "column `handle` does not exist in `users` (with the schema of HEAD)",
    ] {
        assert!(both.contains(wanted), "{wanted}: {both}");
    }
    let backward = r#"{"against":"HEAD","direction":"backward"}"#;
    let backward = serve_with(&root, backward, &moved, "code of HEAD, line 1");
    assert!(!backward.contains("schema of HEAD"), "{backward}");
    let forward = r#"{"against":"HEAD","direction":"forward"}"#;
    let schema = open("schema.sql", NEW_SCHEMA);
    let forward = serve_with(&svc, forward, &schema, "svc/schema.sql");
    assert!(!forward.contains("code of HEAD"), "{forward}");
    let files = serve_with(
        &svc,
        r#"{"against":"base.sql"}"#,
        &moved,
        "schema of base.sql",
    );
    assert!(!files.contains("code of"), "{files}");
    let missing = serve_with(
        &svc,
        r#"{"against":"nope"}"#,
        &moved,
        "unknown revision 'nope'",
    );
    assert!(missing.contains("showMessage"), "{missing}");
    std::fs::remove_dir_all(&root).expect("removes");
}

#[test]
fn completes_the_commands_in_each_shell_and_the_rules_where_it_can() {
    let root = std::env::temp_dir();
    for (shell, rules) in [
        ("bash", true),
        ("elvish", false),
        ("fish", true),
        ("nushell", true),
        ("powershell", false),
        ("zsh", true),
    ] {
        let (code, out, _) = sqlty(&root, &["generate-shell-completion", shell], &[]);
        assert_eq!(code, 0, "{shell}");
        assert!(out.contains("check"), "{shell}");
        assert_eq!(out.contains("select-star"), rules, "{shell}");
    }
}

#[test]
fn checks_out_what_the_configuration_of_the_revision_names() {
    let found = "app/q.py:1: [unknown-column] column `bio` does not exist in `users` \
                 (backward: the queries of HEAD against the schema of the working tree)\n\
                 Found 1 breaking change(s)\n";
    let root = project(
        "sparse",
        &[("app/q.py", "bios = \"--sql\\nSELECT bio FROM users\"\n")],
    );
    git(&root, &["init", "--quiet"]);
    for (schema, wanted) in [
        ("[\"schema.sql\", \"missing.sql\"]", (1, found)),
        ("\"*.sql\"", (1, found)),
        ("\".\"", (1, found)),
        ("\"missing.sql\"", (0, "")),
        ("1", (2, "")),
    ] {
        write(
            &root,
            "pyproject.toml",
            &format!("[tool.sqlty]\nschema = {schema}\n"),
        );
        write(&root, "schema.sql", OLD_SCHEMA);
        git(&root, &["add", "."]);
        git(&root, &["commit", "--quiet", "--allow-empty", "-m", schema]);
        write(&root, "schema.sql", NEW_SCHEMA);
        let (code, out, _) = breaking(&root, &["--against", "HEAD", "app"]);
        assert_eq!((code, out.as_str()), wanted, "{schema}");
    }
    std::fs::remove_dir_all(&root).expect("removes");
}

#[test]
fn judges_against_each_snapshot_of_a_directory() {
    let files = [MIGRATIONS, ("migrations/0001.sql", EVENTS)];
    let root = project("snapshots", &files);
    for name in ["monday", "tuesday"] {
        let saved = breaking(&root, &["--save", &format!("snapshots/{name}.json")]);
        assert_eq!(saved, (0, String::new(), String::new()));
    }
    write(&root, "snapshots/notes.txt", "");
    write(&root, "empty/notes.txt", "");
    write(&root, "migrations/0002.sql", INDEX);
    let (code, out, err) = breaking(&root, &["--against", "snapshots"]);
    assert_eq!((code, err.as_str()), (0, ""));
    for label in ["monday", "tuesday"] {
        let wanted = format!("the working tree runs that {label} does not have)\n");
        assert!(out.contains(&wanted), "{label}: {out}");
    }
    let (code, _, err) = breaking(&root, &["--against", "empty"]);
    assert_eq!(
        (code, err.as_str()),
        (2, "sqlty: error: empty has no schema .sql files\n")
    );
    std::fs::remove_dir_all(&root).expect("removes");
}

#[test]
fn a_migration_two_schemas_hold_is_reported_once_at_the_strictest_severity() {
    let strict =
        "[tool.sqlty]\nmigrations = [\"../migrations/0001.sql\", \"../migrations/0002.sql\"]\n\
        [tool.sqlty.rules]\nmissing-concurrently = \"error\"\n";
    let files = [
        (
            "app/pyproject.toml",
            "[tool.sqlty]\nmigrations = \"../migrations/\"\n",
        ),
        ("app/q.py", "x = 1\n"),
        ("jobs/pyproject.toml", strict),
        ("jobs/j.py", "x = 1\n"),
        ("web/pyproject.toml", "[tool.sqlty]\nmigrations = [\"../migrations/0001.sql\", \"../migrations/0000.sql\", \"../migrations/0002.sql\"]\n"),
        ("web/w.py", "x = 1\n"),
        ("migrations/0000.sql", USERS),
        ("migrations/0001.sql", EVENTS),
    ];
    let root = project("strictest", &files);
    let (code, ..) = breaking(&root, &["--save", "snapshot.json"]);
    assert_eq!(code, 0);
    write(&root, "migrations/0002.sql", INDEX);
    let (code, out, err) = breaking(&root, &["--against", "snapshot.json"]);
    assert_eq!((code, err.as_str()), (1, ""), "{out}");
    assert_eq!(out.matches("migrations/0002.sql").count(), 1, "{out}");
    std::fs::remove_dir_all(&root).expect("removes");
}

#[test]
fn breaking_reports_as_its_flags_say() {
    let config = ("pyproject.toml", "[tool.sqlty]\nschema = \"schema.sql\"\n");
    let files = [
        config,
        ("schema.sql", NEW_SCHEMA),
        ("app/q.py", NEW_CODE),
        ("lib/q.py", NEW_CODE),
    ];
    let root = project("breaking-flags", &files);
    save_snapshot(&root);
    write(&root, "schema.sql", OLD_SCHEMA);
    let against = ["--against", "snapshot.json"];
    let run = |args: &[&str]| breaking(&root, &[&against[..], args].concat());
    let (code, out, _) = run(&["--output-format", "json"]);
    let rows: serde_json::Value = serde_json::from_str(&out).expect("JSON");
    assert_eq!(
        (code, rows[0]["rule"].as_str()),
        (1, Some("unknown-column"))
    );
    let (code, out, _) = run(&["--output-format", "sarif"]);
    let log: serde_json::Value = serde_json::from_str(&out).expect("JSON");
    let message = &log["runs"][0]["results"][0]["message"]["text"];
    assert!(
        message
            .as_str()
            .is_some_and(|text| text.contains("(backward: the queries")),
        "{out}"
    );
    assert_eq!(code, 1);
    assert_eq!(run(&["--quiet"]), (1, String::new(), String::new()));
    let (code, out, _) = run(&["--direction", "backward", "app"]);
    assert_eq!(code, 1);
    assert!(out.starts_with("app/q.py:1:"), "{out}");
    assert_eq!(out.matches("q.py").count(), 1, "{out}");
    let (code, _, err) = run(&["/"]);
    assert_eq!(code, 2);
    assert_eq!(
        err,
        format!(
            "sqlty: error: / is not in {}\n",
            root.canonicalize().expect("exists").display()
        )
    );
    let (code, _, err) = breaking(&root, &[]);
    assert_eq!(
        (code, err.as_str()),
        (
            2,
            "sqlty: error: sqlty breaking needs --against, --save or both\n"
        )
    );
    write(&root, "snapshot.json", "{\"sqlty\": 0}");
    let (code, _, err) = run(&[]);
    assert_eq!(code, 2);
    assert!(
        err.ends_with("snapshot.json is not a sqlty snapshot of format 1\n"),
        "{err}"
    );
    std::fs::remove_dir_all(&root).expect("removes");
}

#[cfg(unix)]
#[test]
fn watch_checks_each_change_until_interrupted() {
    use std::io::{BufRead, BufReader};
    use std::process::Stdio;

    let config = ("pyproject.toml", "[tool.sqlty]\nschema = \"schema.sql\"\n");
    let root = project("watch", &[config, SCHEMA, QUERIES]);
    let mut watching = Command::new(env!("CARGO_BIN_EXE_sqlty"))
        .args(["check", "--watch"])
        .current_dir(&root)
        .env_remove("VIRTUAL_ENV")
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .expect("starts");
    let mut lines = BufReader::new(watching.stdout.take().expect("piped")).lines();
    let mut wait_for = |wanted: &str| {
        let found = lines
            .by_ref()
            .map_while(Result::ok)
            .find(|line| line.starts_with(wanted));
        assert!(found.is_some(), "{wanted}");
    };
    wait_for("Found 1 error(s)");
    write(
        &root,
        QUERIES.0,
        &QUERIES.1.replace("SELECT id", "SELECT nope"),
    );
    wait_for("Found 2 error(s)");
    let pid = watching.id().to_string();
    let killed = Command::new("kill").args(["-INT", &pid]).status();
    assert!(killed.expect("runs kill").success());
    let code = watching.wait().expect("exits").code();
    assert_eq!(code, Some(sqlty_cli::EXIT_INTERRUPTED));
    std::fs::remove_dir_all(&root).expect("removes");
}

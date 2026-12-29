//! The project of a command line's paths or an editor's root: what `Workspace` reads,
//! checks, fixes and reports of its Python files, through the crate's public API.

#![expect(clippy::expect_used, reason = "a failed setup fails the test")]

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use sqlty_project::{
    par_map, Checker, Configs, Disk, FileSettings, Flags, Options, SchemaSource, Shared, Workspace,
};
use sqlty_python::checker::Diagnostic;
use sqlty_python::project::{normalized, Discovery, Files, Kind, Listing, Read};

struct Tree(BTreeMap<PathBuf, &'static [u8]>);

impl Files for Tree {
    fn read(&self, path: &Path) -> Read {
        self.0
            .get(path)
            .filter(|data| **data != b"<unreadable>")
            .map_or(Read::Missing, |data| Read::Text(data.to_vec()))
    }

    fn list(&self, path: &Path) -> Listing {
        let path = &normalized(path);
        if path.ends_with("unread") {
            return Listing::Unread;
        }
        let mut entries: Vec<(String, Kind)> = Vec::new();
        for file in self.0.keys() {
            let Ok(rest) = file.strip_prefix(path) else {
                continue;
            };
            let mut parts = rest.components();
            let Some(name) = parts.next() else { continue };
            let name = name.as_os_str().to_string_lossy().into_owned();
            let kind = if parts.next().is_some() {
                Kind::Dir
            } else {
                Kind::File
            };
            if !entries.iter().any(|(seen, _)| *seen == name) {
                entries.push((name, kind));
            }
        }
        if entries.is_empty() {
            Listing::Missing
        } else {
            Listing::Entries(entries)
        }
    }

    fn is_link(&self, path: &Path) -> bool {
        path.ends_with("linked.py")
    }
}

const CONFIG: &str = "[tool.sqlty]\nschema = \"schema.sql\"\n\n[[tool.sqlty.functions]]\nimport-path = \"app.db.fetch\"\nquery-param = \"query\"\n";

fn opened(files: &[(&str, &'static str)]) -> Workspace {
    open(files).expect("opens")
}

fn open(files: &[(&str, &'static str)]) -> Result<Workspace, String> {
    let tree = Tree(
        files
            .iter()
            .map(|(path, text)| (PathBuf::from(path), text.as_bytes()))
            .collect(),
    );
    Workspace::root(Path::new("/repo"), Arc::new(tree), (3, 14), Vec::new())
}

fn project() -> Workspace {
    opened(&[
        ("/repo/pyproject.toml", CONFIG),
        ("/repo/schema.sql", "CREATE TABLE users (id INT NOT NULL);"),
        ("/repo/app/__init__.py", ""),
        ("/repo/app/db.py", "def fetch(query: str) -> list: ...\n"),
        (
            "/repo/queries.sql",
            "-- name: one\nSELECT nope FROM users;\n",
        ),
    ])
}

fn rules(found: &[Diagnostic]) -> Vec<&'static str> {
    found.iter().map(|found| found.rule.name()).collect()
}

#[test]
fn checks_a_buffer_against_the_schema_and_its_ignores() {
    let mut workspace = project();
    let path = Path::new("/repo/app/q.py");
    let found = workspace
        .check(path, "q = \"--sql\\nSELECT nope FROM users\"\n")
        .expect("checks");
    assert_eq!(rules(&found), ["unknown-column"]);
    let ignored = "q = \"--sql\\nSELECT nope FROM users\"  # sqlty: ignore[unknown-column]\n";
    assert_eq!(
        rules(&workspace.check(path, ignored).expect("checks")),
        Vec::<&str>::new()
    );
}

#[test]
fn checks_the_calls_of_configured_and_project_helpers() {
    let mut workspace = project();
    let text = "from app.db import fetch\n\nfetch(\"SELECT nope FROM users\")\n";
    let found = workspace
        .check(Path::new("/repo/app/use.py"), text)
        .expect("checks");
    assert_eq!(rules(&found), ["unknown-column"]);
    assert_eq!(
        workspace
            .completion(Path::new("/repo/app/use.py"))
            .expect("completes")
            .helper_starts,
        [32]
    );
}

#[test]
fn checks_the_calls_of_a_helper_annotated_in_the_project() {
    let mut workspace = opened(&[
        ("/repo/pyproject.toml", "[tool.sqlty]\nschema = \"schema.sql\"\n"),
        ("/repo/schema.sql", "CREATE TABLE users (id INT NOT NULL);"),
        (
            "/repo/db.py",
            "from typing import Annotated, LiteralString\nfrom sqlty import SQL\n\ndef run(query: Annotated[LiteralString, SQL]) -> None: ...\n",
        ),
    ]);
    let found = workspace
        .check(
            Path::new("/repo/use.py"),
            "from db import run\n\nrun(\"SELECT nope FROM users\")\n",
        )
        .expect("checks");
    assert_eq!(rules(&found), ["unknown-column"]);
}

#[test]
fn a_project_never_binds_the_helpers_of_a_sibling() {
    let helper = "from typing import Annotated, LiteralString\nfrom sqlty import SQL\n\ndef run(query: Annotated[LiteralString, SQL]) -> None: ...\n";
    let call = "from pkg.db import run\n\nrun(\"SELECT nope FROM users\")\n";
    let mut workspace = opened(&[
        (
            "/repo/a/pyproject.toml",
            "[tool.sqlty]\nschema = \"schema.sql\"\n",
        ),
        (
            "/repo/a/schema.sql",
            "CREATE TABLE users (id INT NOT NULL);",
        ),
        ("/repo/a/pkg/__init__.py", ""),
        ("/repo/a/pkg/db.py", helper),
        ("/repo/a/plain.py", "x = 1\n"),
        (
            "/repo/b/pyproject.toml",
            "[tool.sqlty]\nschema = \"schema.sql\"\n",
        ),
        (
            "/repo/b/schema.sql",
            "CREATE TABLE users (id INT NOT NULL);",
        ),
        ("/repo/b/plain.py", "x = 1\n"),
        ("/repo/loose.py", "x = 1\n"),
    ]);
    let loose = workspace.check(Path::new("/repo/loose.py"), "x = 1\n");
    assert_eq!(rules(&loose.expect("checks")), Vec::<&str>::new());
    let (a, b) = (Path::new("/repo/a/use.py"), Path::new("/repo/b/use.py"));
    for edit in ["x = 1\n", "x = 2\n", "x = 3\n"] {
        for plain in ["/repo/a/plain.py", "/repo/b/plain.py"] {
            let found = workspace.check(a, call).expect("checks");
            assert_eq!(rules(&found), ["unknown-column"]);
            let found = workspace.check(b, call).expect("checks");
            assert_eq!(rules(&found), Vec::<&str>::new());
            workspace.check(Path::new(plain), edit).expect("checks");
        }
    }
}

#[test]
fn a_script_folder_binds_its_own_module_of_a_shared_stem() {
    let row =
        |kind| format!("from typing import NamedTuple\n\nclass Row(NamedTuple):\n    id: {kind}\n");
    let (text, int) = (row("str"), row("int"));
    let run = "from helpers import Row\nfrom sqlty import SQL\n\nq = SQL[Row](\"--sql\\nSELECT id FROM users\")\n";
    let mut workspace = opened(&[
        (
            "/repo/pyproject.toml",
            "[tool.sqlty]\nschema = \"schema.sql\"\n",
        ),
        ("/repo/schema.sql", "CREATE TABLE users (id INT NOT NULL);"),
        (
            "/repo/tools/helpers.py",
            "from typing import NamedTuple\n\nclass Row(NamedTuple):\n    id: int\n",
        ),
    ]);
    let (scripts, tools) = (
        Path::new("/repo/scripts/run.py"),
        Path::new("/repo/tools/run.py"),
    );
    workspace.update(Path::new("/repo/scripts/helpers.py"), &text);
    let module = Path::new("/repo/scripts/helpers.py");
    let bare =
        |names: Option<&[String]>| names.unwrap_or_default().contains(&"helpers".to_string());
    assert!(bare(workspace.names(module)) && !bare(workspace.shared_names_of(module)));
    for (helpers, reported) in [(&text, vec!["column-type-mismatch"]), (&int, Vec::new())] {
        workspace.update(Path::new("/repo/scripts/helpers.py"), helpers);
        let found = workspace.check(scripts, run).expect("checks");
        assert_eq!(rules(&found), reported);
        for _ in 0..2 {
            let found = workspace.check(tools, run).expect("checks");
            assert_eq!(rules(&found), Vec::<&str>::new());
        }
    }
}

#[test]
fn an_edit_below_a_script_folder_reaches_the_scripts_that_import_it() {
    let row =
        |kind| format!("from typing import NamedTuple\n\nclass Row(NamedTuple):\n    id: {kind}\n");
    let run = "from lib.rows import Row\nfrom sqlty import SQL\n\nq = SQL[Row](\"--sql\\nSELECT id FROM users\")\n";
    let mut workspace = opened(&[
        (
            "/repo/pyproject.toml",
            "[tool.sqlty]\nschema = \"schema.sql\"\n",
        ),
        ("/repo/schema.sql", "CREATE TABLE users (id INT NOT NULL);"),
        ("/repo/src/shared.py", ""),
        ("/repo/scripts/shared/rows.py", "Row = str\n"),
    ]);
    let (rows, scripts) = (
        Path::new("/repo/scripts/lib/rows.py"),
        Path::new("/repo/scripts/run.py"),
    );
    for (kind, reported) in [("str", vec!["column-type-mismatch"]), ("int", Vec::new())] {
        workspace.update(rows, &row(kind));
        let found = workspace.check(scripts, run).expect("checks");
        assert_eq!(rules(&found), reported);
    }
    let shared = run.replace("lib.rows", "shared.rows");
    let found = workspace.check(scripts, &shared).expect("checks");
    assert_eq!(rules(&found), Vec::<&str>::new());
}

#[test]
fn a_folder_of_scripts_names_the_modules_below_it() {
    let workspace = opened(&[
        ("/repo/pyproject.toml", "[tool.sqlty]\n"),
        ("/repo/scripts/run.py", "import lib.deep.rows\n"),
        ("/repo/scripts/lib/deep/rows.py", ""),
    ]);
    let rows = PathBuf::from("/repo/scripts/lib/deep/rows.py");
    let folder = (PathBuf::from("/repo/scripts"), "lib.deep.rows".to_string());
    assert_eq!(
        workspace.nested_names(),
        BTreeMap::from([(rows, BTreeMap::from([folder]))])
    );
}

#[test]
fn named_scripts_follow_the_folder_they_share_and_one_that_lists_nothing() {
    let run = b"import lib.rows\n";
    let files = tree(&[
        ("/repo/pyproject.toml", b"[tool.sqlty]\n"),
        ("/repo/scripts/run.py", run),
        ("/repo/scripts/again.py", run),
        ("/repo/scripts/lib/rows.py", b""),
        ("/repo/unread/run.py", run),
    ]);
    let named = [
        "/repo/scripts/run.py",
        "/repo/scripts/again.py",
        "/repo/unread/run.py",
    ];
    let workspace = command(&files, &named, flags(&files, None, &[])).expect("opens");
    assert!(workspace
        .text(Path::new("/repo/scripts/lib/rows.py"))
        .is_some());
}

#[test]
fn the_standard_library_of_the_project_version_hides_a_folder_of_its_name() {
    let run = |top| {
        format!("from {top}.rows import Row\nfrom sqlty import SQL\n\nq = SQL[Row](\"--sql\\nSELECT id FROM users\")\n")
    };
    let row = "from typing import NamedTuple\n\nclass Row(NamedTuple):\n    id: str\n";
    let (cgi, compression) = (run("cgi"), run("compression"));
    for (version, hidden) in [("3.12", "cgi"), ("3.14", "compression")] {
        let config =
            format!("[tool.sqlty]\nschema = \"schema.sql\"\npython-version = \"{version}\"\n");
        let root = disk_project(
            &format!("nested-stdlib-{version}"),
            &[
                ("pyproject.toml", &config),
                ("schema.sql", "CREATE TABLE users (id INTEGER NOT NULL);"),
                ("scripts/cgi/rows.py", row),
                ("scripts/compression/rows.py", row),
                ("scripts/with_cgi.py", &cgi),
                ("scripts/with_compression.py", &compression),
            ],
        );
        for (top, script, text) in [
            ("cgi", "scripts/with_cgi.py", &cgi),
            ("compression", "scripts/with_compression.py", &compression),
        ] {
            for named in [".", script] {
                let mut workspace = open_named(&root, named, true);
                let found = workspace.check(&root.join(script), text).expect("checks");
                assert_eq!(
                    !found.is_empty(),
                    top != hidden,
                    "{version} {named} {script}"
                );
            }
        }
        fs::remove_dir_all(&root).expect("removes");
    }
}

struct Links {
    tree: Tree,
    targets: BTreeMap<PathBuf, PathBuf>,
}

impl Files for Links {
    fn read(&self, path: &Path) -> Read {
        self.tree.read(path)
    }

    fn list(&self, path: &Path) -> Listing {
        self.tree.list(path)
    }

    fn canonical(&self, path: &Path) -> PathBuf {
        self.targets
            .get(path)
            .cloned()
            .unwrap_or_else(|| normalized(path))
    }

    fn is_link(&self, path: &Path) -> bool {
        self.targets.contains_key(path)
    }
}

#[test]
fn a_linked_file_is_checked_with_the_configuration_of_its_target() {
    let tree = Tree(BTreeMap::from([
        (
            PathBuf::from("/repo/pyproject.toml"),
            b"[tool.sqlty]\n".as_slice(),
        ),
        (
            PathBuf::from("/repo/lib/pyproject.toml"),
            b"[tool.sqlty]\ndialect = \"sqlite\"\n".as_slice(),
        ),
        (PathBuf::from("/repo/app/linked.py"), b"x = 1\n".as_slice()),
        (PathBuf::from("/repo/lib/real.py"), b"x = 1\n".as_slice()),
        (PathBuf::from("/repo/app/plain.py"), b"y = 1\n".as_slice()),
    ]));
    let links = Links {
        tree,
        targets: BTreeMap::from([(
            PathBuf::from("/repo/app/linked.py"),
            PathBuf::from("/repo/lib/real.py"),
        )]),
    };
    let mut workspace =
        Workspace::root(Path::new("/repo"), Arc::new(links), (3, 14), Vec::new()).expect("opens");
    assert_eq!(
        workspace
            .settings(Path::new("/repo/app/linked.py"))
            .expect("settings")
            .dialect,
        "sqlite"
    );
    assert_eq!(
        workspace
            .settings(Path::new("/repo/app/plain.py"))
            .expect("settings")
            .dialect,
        "postgres"
    );
}

#[test]
fn the_root_directory_has_settings_of_its_own() {
    let mut workspace = project();
    assert_eq!(
        workspace
            .settings(Path::new("/"))
            .expect("settings")
            .dialect,
        "postgres"
    );
}

#[test]
fn checks_only_the_sql_files_queries_names() {
    let mut workspace = project();
    let text = "-- name: one\nSELECT nope FROM users;\n";
    assert_eq!(
        rules(
            &workspace
                .check(Path::new("/repo/queries.sql"), text)
                .expect("checks")
        ),
        Vec::<&str>::new()
    );
    let mut named = opened(&[
        (
            "/repo/pyproject.toml",
            "[tool.sqlty]\nschema = \"schema.sql\"\nqueries = [\"queries.sql\"]\n",
        ),
        ("/repo/schema.sql", "CREATE TABLE users (id INT NOT NULL);"),
    ]);
    let found = named
        .check(Path::new("/repo/queries.sql"), text)
        .expect("checks");
    assert_eq!(rules(&found), ["unknown-column"]);
    let star = "-- name: one\nSELECT * FROM users;\n";
    let fixed = named.fix(Path::new("/repo/queries.sql"), star);
    assert_eq!(fixed, Ok(star.replace('*', "id")));
}

#[test]
fn fixes_rewrites_and_strips() {
    let mut workspace = project();
    let path = Path::new("/repo/app/q.py");
    let text = "q = \"--sql\\nSELECT id FROM users\"\n";
    let fixed = workspace.fix(path, text).expect("fixes");
    assert!(
        fixed.ends_with("q = SQL[tuple[int]](\"--sql\\nSELECT id FROM users\")\n"),
        "{fixed}"
    );
    assert_eq!(workspace.rewrite(path, text).expect("rewrites"), fixed);
    assert_eq!(workspace.strip(path, &fixed).expect("strips"), text);
}

#[test]
fn reports_an_invalid_config() {
    let error = open(&[("/repo/pyproject.toml", "[tool.sqlty]\ndialect = \"nope\"\n")]).err();
    assert!(error.is_some_and(|error| error.contains("unknown dialect 'nope'")));
    for config in [
        "[tool.sqlty]\nuntyped = \"nope\"\n",
        "[tool.sqlty]\nuntyped = true\n",
    ] {
        let error = open(&[("/repo/pyproject.toml", config)]).err();
        assert!(error.is_some_and(|error| error.ends_with("must be 'skip' or 'sentinel'")));
    }
    let mut excluded = opened(&[("/repo/.venv/sqlty.toml", "dialect = \"nope\"\n")]);
    let error = excluded
        .check(Path::new("/repo/.venv/q.py"), "x = 1\n")
        .err();
    assert!(error.is_some_and(|error| error.contains("unknown dialect 'nope'")));
}

#[test]
fn routes_files_to_databases_and_overrides() {
    const CONFIG: &str = "[project]\nrequires-python = \">=3.15\"\n\n[tool.sqlty]\nschema = \"app.sql\"\n\n[tool.sqlty.databases.analytics]\ndialect = \"sqlite\"\nschema = \"analytics.sql\"\ninclude = [\"jobs/**\"]\n\n[tool.sqlty.databases.lake]\ndialect = \"duckdb\"\n\n[[tool.sqlty.overrides]]\ninclude = [\"legacy/**\"]\nrules = { unknown-column = \"ignore\" }\n";
    let mut workspace = opened(&[
        ("/repo/pyproject.toml", CONFIG),
        ("/repo/app.sql", "CREATE TABLE users (id TEXT NOT NULL);"),
        (
            "/repo/analytics.sql",
            "CREATE TABLE events (n INTEGER NOT NULL);",
        ),
    ]);
    let events = "q = \"--sql\\nSELECT nope FROM events\"\n";
    let found = workspace
        .check(Path::new("/repo/jobs/q.py"), events)
        .expect("checks");
    assert_eq!(rules(&found), ["unknown-column"]);
    assert_eq!(
        workspace
            .settings(Path::new("/repo/jobs/q.py"))
            .expect("settings")
            .dialect,
        "sqlite"
    );
    let users = "q = \"--sql\\nSELECT nope FROM users\"\n";
    assert_eq!(
        rules(
            &workspace
                .check(Path::new("/repo/app/q.py"), users)
                .expect("checks")
        ),
        ["unknown-column"]
    );
    let ignored = workspace
        .check(Path::new("/repo/legacy/q.py"), users)
        .expect("checks");
    assert_eq!(rules(&ignored), Vec::<&str>::new());
    assert!(
        workspace
            .settings(Path::new("/repo/q.py"))
            .expect("settings")
            .closed_params
    );
    assert_eq!(
        workspace.warnings(),
        ["Table and column names are not checked for duckdb"]
    );
}

#[test]
fn schema_sources_are_each_configuration_once_with_the_overrides_of_their_files() {
    const CONFIG: &str = "[tool.sqlty]\nschema = \"db/\"\n\
        [tool.sqlty.databases.events]\nschema = \"events/\"\ninclude = [\"db/**\"]\n\
        [[tool.sqlty.overrides]]\ninclude = [\"db/**\"]\nrules = { missing-concurrently = \"error\" }\n";
    let files = [
        ("/repo/pyproject.toml", CONFIG),
        ("/repo/db/0001.sql", "CREATE TABLE users (id INT);"),
        ("/repo/events/0001.sql", "CREATE TABLE events (id INT);"),
        ("/repo/app/a.py", ""),
        ("/repo/jobs/j.py", ""),
    ];
    let mut workspace = opened(&files);
    let sources = workspace.schema_sources().expect("reads");
    let named: Vec<_> = sources
        .iter()
        .map(|source| (source.directory.clone(), source.database.as_str()))
        .collect();
    let repo = PathBuf::from("/repo");
    assert_eq!(named, [(repo.clone(), "default"), (repo, "events")]);
    let rule = |source: &SchemaSource| source.files[0].rules.get("missing-concurrently").cloned();
    assert_eq!(rule(&sources[0]), Some("error".to_string()));
    assert_eq!(rule(&sources[1]), None);
    assert_eq!(
        sources[1].files[0].schema_files,
        sources[1].settings.schema_files
    );
    assert!(Arc::ptr_eq(&sources[1].files[0], &sources[1].settings));
    assert!(workspace
        .database(Path::new("/repo/app/_"), "events")
        .expect("reads")
        .is_some_and(|events| Arc::ptr_eq(&events, &sources[1].settings)));
    assert!(workspace
        .database(Path::new("/repo/app/_"), "nope")
        .expect("reads")
        .is_none());

    let plain = [
        ("/repo/pyproject.toml", "[tool.sqlty]\nschema = \"db/\"\n"),
        files[1],
        files[3],
    ];
    let sources = opened(&plain).schema_sources().expect("reads");
    assert!(Arc::ptr_eq(&sources[0].files[0], &sources[0].settings));
}

#[test]
fn migrations_are_the_files_judged_and_schema_the_files_typed() {
    let sources = |config: &'static str| {
        opened(&[
            ("/repo/pyproject.toml", config),
            ("/repo/db/users.sql", "CREATE TABLE users (id INT);"),
            ("/repo/m/0001.sql", "CREATE TABLE users (id BIGINT);"),
            ("/repo/app/a.py", ""),
        ])
        .schema_sources()
        .expect("reads")
    };
    let found = sources("[tool.sqlty]\nschema = \"db/\"\nmigrations = \"m/\"\n");
    let [source] = &found[..] else {
        panic!("one source");
    };
    let paths = |path: &str| vec![PathBuf::from(path)];
    assert_eq!(*source.settings.schema_files, *paths("/repo/db/users.sql"));
    assert_eq!(*source.settings.migration_files, *paths("/repo/m/0001.sql"));
    assert_eq!(
        source.settings.migrations_sql.as_deref(),
        Some("CREATE TABLE users (id BIGINT);")
    );
    assert_eq!(source.migrations.len(), 1);
    let found = sources("[tool.sqlty]\nschema = \"db/\"\nmigrations = \"none/\"\n");
    assert!(found[0].settings.migration_files.is_empty());
    assert_eq!(found[0].settings.migrations_sql.as_deref(), Some(""));
}

#[test]
fn a_driver_query_counts_once_by_its_worst_variant() {
    const MODULE: &str = "import sqlite3\n\ndef run(conn: sqlite3.Connection, kind: int, other):\n    if kind == 1:\n        q = 'DELETE FROM users'\n    elif kind == 2:\n        q = 'SELECT id FROM users'\n    else:\n        q = 'SELECT nope FROM users'\n    conn.execute(q)\n    conn.execute('SELECT id FROM users' if kind else 'SELEC')\n    conn.execute(other)\n    conn.execute('--sql\\nSELECT id FROM users')\n";
    let mut workspace = opened(&[
        (
            "/repo/pyproject.toml",
            "[tool.sqlty]\nschema = \"app.sql\"\n",
        ),
        ("/repo/app.sql", "CREATE TABLE users (id INT NOT NULL);"),
        ("/repo/q.py", MODULE),
    ]);
    let counts: BTreeMap<_, _> = workspace.statistics_all().expect("counts")[0]
        .clone()
        .into_iter()
        .collect();
    assert_eq!(
        counts,
        BTreeMap::from([
            ("dynamic-query", 1),
            ("partially typed", 1),
            ("typed", 1),
            ("unparsed", 1),
            ("variant partially typed", 1),
            ("variant queries", 2),
            ("variant typed", 2),
            ("variant unparsed", 1),
            ("variant without rows", 1),
            ("variants", 5),
        ])
    );
}

#[test]
fn queries_of_another_dialect_are_counted_and_typed() {
    const CONFIG: &str = "[project]\nrequires-python = \">=3.15\"\n\n[tool.sqlty]\nschema = \"app.sql\"\n\n[tool.sqlty.databases.lite]\ndialect = \"sqlite\"\nschema = \"lite.sql\"\n\n[tool.sqlty.databases.copy]\ninclude = [\"copy/**\"]\n";
    let mut workspace = opened(&[
        ("/repo/pyproject.toml", CONFIG),
        ("/repo/app.sql", "CREATE TABLE users (id INT NOT NULL);"),
        ("/repo/lite.sql", "CREATE TABLE events (n INTEGER NOT NULL);"),
        (
            "/repo/q.py",
            "q = \"--sql sqlty: db=lite\\nSELECT n FROM events\"\nu = \"--sql sqlty: db=lite\\nSELECT nope FROM events\"\n",
        ),
    ]);
    let schemas: Vec<_> = workspace
        .databases(Path::new("/repo/q.py"))
        .expect("reads")
        .into_iter()
        .map(|(_, settings)| settings.schema.clone().expect("loaded"))
        .collect();
    assert_eq!(schemas.len(), 3);
    assert!(schemas[2].shares_data(&schemas[0]) && !schemas[1].shares_data(&schemas[0]));
    let counts = workspace.statistics_all().expect("counts");
    assert_eq!(counts[0].get("typed"), Some(&1));
    assert_eq!(counts[0].get("partially typed"), Some(&1));

    let sql = "-- name: add\n-- sqlty: db=lite\nINSERT INTO events (n) VALUES (1);\n\n-- name: all\n-- sqlty: db=lite\nSELECT n FROM events;\n\n-- name: odd\n-- sqlty: db=lite\nSELECT nope FROM events;\n";
    let listed = workspace
        .query_types(Path::new("sql/lite.sql"), sql)
        .expect("types");
    assert_eq!(
        listed,
        ["add() -> None", "all() -> tuple[int]", "odd() -> unknown"]
    );
}

#[test]
fn each_database_checks_the_versions_it_sets_or_inherits() {
    const CONFIG: &str = "[tool.sqlty]\nversion = \">=16\"\n\n[tool.sqlty.databases.new]\nversion = \">=17\"\n\n[tool.sqlty.databases.same]\n\n[tool.sqlty.databases.lite]\ndialect = \"sqlite\"\n\n[tool.sqlty.databases.pg]\ndialect = \"postgres\"\n";
    let mut workspace = opened(&[("/repo/pyproject.toml", CONFIG)]);
    let merge = "MERGE INTO t USING s ON t.id = s.id WHEN MATCHED THEN DELETE RETURNING t.id";
    let found = |workspace: &mut Workspace, database: &str| {
        let text = format!("q = SQL[tuple[int]](\"--sql sqlty:db={database}\\n{merge}\")\n");
        let found = workspace
            .check(Path::new("/repo/q.py"), &text)
            .expect("checks");
        found
            .iter()
            .filter(|found| found.rule.name() == "unsupported-syntax")
            .map(|found| found.message.clone())
            .collect::<Vec<_>>()
    };
    let gap = "`MERGE ... RETURNING` needs PostgreSQL 17; this database allows >=16";
    assert_eq!(found(&mut workspace, "default"), [gap]);
    assert_eq!(found(&mut workspace, "same"), [gap]);
    assert!(found(&mut workspace, "new").is_empty());
    assert!(found(&mut workspace, "pg").is_empty());
}

#[test]
fn types_a_sqlc_slice_as_a_list_of_the_compared_column() {
    let mut workspace = opened(&[
        (
            "/repo/pyproject.toml",
            "[tool.sqlty]\ndialect = \"mysql\"\nschema = \"schema.sql\"\n",
        ),
        (
            "/repo/schema.sql",
            "CREATE TABLE users (id INT PRIMARY KEY, name TEXT NOT NULL);",
        ),
    ]);
    let sql = "-- name: ListUsers :many\nSELECT id FROM users WHERE id IN (sqlc.slice(ids));\n\n-- name: Named :many\nSELECT id FROM users WHERE id IN (sqlc.slice('ids')) AND name = @name;\n\n-- name: Misplaced :one\nSELECT id FROM users WHERE id = sqlc.slice(id);\n";
    assert_eq!(
        workspace
            .query_types(Path::new("queries.sql"), sql)
            .expect("types"),
        [
            "ListUsers(ids: list[int]) -> tuple[int]",
            "Named(ids: list[int], name: str) -> tuple[int]",
            "Misplaced(id: int) -> tuple[int]",
        ]
    );
}

#[test]
fn warns_once_about_what_the_schemas_do_not_read() {
    let workspace = opened(&[
        (
            "/repo/pyproject.toml",
            "[tool.sqlty]\nschema = [\"schema.sql\", \"gone.sql\", \"none/*.sql\"]\n\
             types = { DATE = \"str\" }\n\
             [tool.sqlty.databases.logs]\ntypes = { \"t.c\" = \"int\" }\n",
        ),
        (
            "/repo/schema.sql",
            "CREATE VIEW bad (a) AS SELECT id FROM (;\nCREATE TYPE mood AS ENUM ('a') FOO;",
        ),
    ]);
    assert_eq!(
        workspace.warnings(),
        [
            "Schema pattern matches no files: none/*.sql",
            "Schema file not found: /repo/gone.sql",
            "Schema view bad could not be parsed; its columns are unknown",
            "Schema statement could not be parsed and is ignored: CREATE TYPE mood AS ENUM ('a') FOO",
        ]
    );
}

#[test]
fn reads_max_query_variants_with_preview() {
    let mut workspace = opened(&[(
        "/repo/pyproject.toml",
        "[tool.sqlty]\npreview = true\nmax-query-variants = 5\n",
    )]);
    let settings = workspace
        .settings(Path::new("/repo/a.py"))
        .expect("settings");
    assert_eq!(settings.variants, Some(5));
}

#[test]
fn the_entry_nearest_a_file_types_a_shared_column() {
    let mut workspace = opened(&[
        (
            "/repo/base/sqlty.toml",
            "schema = \"schema.sql\"\n[types]\n\"b.a_id\" = \"app.Base\"\n\"b.other\" = \"app.O\"\n",
        ),
        (
            "/repo/base/schema.sql",
            "CREATE TABLE a (id INT PRIMARY KEY); CREATE TABLE b (a_id INT REFERENCES a, other INT);\n\
             CREATE TABLE c (a_id INT REFERENCES a);",
        ),
        (
            "/repo/sqlty.toml",
            "extend = \"base/sqlty.toml\"\n[types]\n\"c.a_id\" = \"app.Child\"\n\
             [databases.logs]\ninclude = [\"logs\"]\ntypes = { \"b.a_id\" = \"app.Logs\" }\n",
        ),
    ]);
    let mut typed = |path: &str| {
        let sql = "-- name: q\nSELECT a.id, b.other FROM a, b;\n";
        workspace.query_types(Path::new(path), sql).expect("types")
    };
    assert_eq!(
        typed("/repo/base/q.sql"),
        ["q() -> tuple[app.Base, app.O | None]"]
    );
    assert_eq!(
        typed("/repo/q.sql"),
        ["q() -> tuple[app.Child, app.O | None]"]
    );
    assert_eq!(
        typed("/repo/logs/q.sql"),
        ["q() -> tuple[app.Logs, app.O | None]"]
    );
}

#[test]
fn warns_about_a_schema_too_large_to_load() {
    let columns: Vec<String> = (0..=4096).map(|i| format!("c{i} int")).collect();
    let schema = format!("CREATE TABLE wide ({});", columns.join(", "));
    let workspace = opened(&[
        (
            "/repo/pyproject.toml",
            "[tool.sqlty]\nschema = \"schema.sql\"\n",
        ),
        ("/repo/schema.sql", schema.leak()),
    ]);
    assert_eq!(
        workspace.warnings(),
        ["Schema is too large to load; ignored: public.wide"]
    );
}

#[test]
fn reads_the_project_without_a_configuration() {
    let mut workspace = opened(&[
        ("/repo/pyproject.toml", "[tool"),
        ("/repo/broken.py", "x = (\n"),
        ("/repo/gone.py", "<unreadable>"),
    ]);
    let path = Path::new("/repo/broken.py");
    let found = workspace
        .check(path, "q = \"--sql\\nSELECT 1\"  # sqlty: ignore\nx = (\n")
        .expect("checks");
    assert_eq!(rules(&found), Vec::<&str>::new());
    let completion = workspace.completion(path).expect("completes");
    assert_eq!(completion.helper_starts, Vec::<usize>::new());
    assert_eq!(completion.dialect, "postgres");
}

#[test]
fn a_typescript_file_has_a_completion_context_without_a_check() {
    let mut workspace = opened(&[
        (
            "/repo/sqlty.toml",
            "schema = \"schema.sql\"\ndialect = \"mysql\"\n",
        ),
        ("/repo/schema.sql", "CREATE TABLE users (id INT NOT NULL);"),
    ]);
    let completion = workspace
        .completion(Path::new("/repo/web/rows.ts"))
        .expect("completes");
    assert_eq!(completion.dialect, "mysql");
    assert!(completion.schema.is_some());
    assert!(workspace
        .completion(Path::new("/repo/web/rows.py"))
        .is_none());
}

#[test]
fn writes_the_types_the_settings_ask_for() {
    let mut workspace = opened(&[
        (
            "/repo/pyproject.toml",
            "[tool.sqlty]\nschema = \"schema.sql\"\nuntyped = \"sentinel\"\n\
             json-types = \"typing.TypedDict\"\ndriver = \"psycopg\"\n\
             types = { \"users.id\" = \"app.UserId\" }\nrules = { sqruff = \"warn\" }\n",
        ),
        (
            "/repo/schema.sql",
            "CREATE TABLE users (id INT NOT NULL, meta JSON NOT NULL);",
        ),
    ]);
    let path = Path::new("/repo/q.py");
    let text =
        "q = \"--sql\\nSELECT id, json_build_object('a', 1) AS m FROM users WHERE id = %(id)s\"\n";
    let rewritten = workspace.rewrite(path, text).expect("rewrites");
    assert!(rewritten.contains("app.UserId"), "{rewritten}");
    assert!(rewritten.contains("TypedDict"), "{rewritten}");
    let found = workspace
        .check(path, "q = \"--sql\\nselect distinct(id) from users\"\n")
        .expect("checks");
    assert_eq!(rules(&found), ["stale-rewrite", "sqruff"]);
}

#[test]
fn writes_no_parameter_types_when_turned_off() {
    let mut workspace = opened(&[(
        "/repo/pyproject.toml",
        "[tool.sqlty]\nparam-types = false\n",
    )]);
    let text = "q = \"--sql\\nSELECT 1::INTEGER WHERE 1 = %s\"\n";
    let rewritten = workspace
        .rewrite(Path::new("/repo/q.py"), text)
        .expect("rewrites");
    assert!(rewritten.contains("SQL[tuple[int]]("), "{rewritten}");
}

#[test]
fn reports_invalid_settings() {
    for (config, error) in [
        ("json-types = \"nope\"", "json-types must be 'typing.Any', 'typing.TypedDict' or 'sqlty.JSON'"),
        ("import-style = \"nope\"", "Unsupported import-style: 'nope'"),
        ("row-style = \"nope\"", "row-style must be one of: tuple, namedtuple, typeddict, dataclass, pydantic"),
        ("schema = \"schema.sql\"\ntypes = { \"(\" = \"int\" }", "[tool.sqlty.types]: "),
        ("[tool.sqlty.databases.logs]\nschema = \"schema.sql\"\n[tool.sqlty.types]\n\"(\" = \"int\"", "[tool.sqlty.types]: "),
    ] {
        let text: &'static str = Box::leak(format!("[tool.sqlty]\n{config}\n").into_boxed_str());
        let found = open(&[("/repo/pyproject.toml", text), ("/repo/schema.sql", "CREATE TABLE t (a INT);")]);
        let found = found.err().unwrap_or_default();
        assert!(found.contains(error), "{config}: {found}");
    }
}

#[test]
fn merges_the_rules_of_databases_and_overrides() {
    let mut workspace = opened(&[
        (
            "/repo/pyproject.toml",
            "[tool.sqlty]\nrules = { select-star = \"error\" }\n\
             [tool.sqlty.databases.logs]\ndialect = \"sqlite\"\ninclude = [\"logs/**\"]\n\
             rules = { select-star = \"ignore\" }\n",
        ),
        (
            "/repo/sub/pyproject.toml",
            "[tool.sqlty]\n[[tool.sqlty.overrides]]\ninclude = [\"old/**\"]\n",
        ),
    ]);
    let text = "q = \"--sql\\nSELECT * FROM t\"\n";
    let logs = workspace
        .check(Path::new("/repo/logs/q.py"), text)
        .expect("checks");
    assert_eq!(rules(&logs), Vec::<&str>::new());
    let old = workspace
        .check(Path::new("/repo/sub/old/q.py"), text)
        .expect("checks");
    assert_eq!(rules(&old), Vec::<&str>::new());
}

#[test]
fn registers_helpers_found_on_the_extra_roots() {
    let tree = Tree(BTreeMap::from([
        (
            PathBuf::from("/repo/pyproject.toml"),
            b"[tool.sqlty]\n[[tool.sqlty.functions]]\nimport-path = \"lib.fetch\"\nquery-param = \"query\"\n".as_slice(),
        ),
        (PathBuf::from("/site/lib.py"), b"def fetch(query: str) -> None: ...\n".as_slice()),
    ]));
    let mut workspace = Workspace::root(
        Path::new("/repo"),
        Arc::new(tree),
        (3, 14),
        vec![PathBuf::from("/site")],
    )
    .expect("opens");
    let text = "from lib import fetch\n\nfetch(\"SELEC 1\")\n";
    let found = workspace
        .check(Path::new("/repo/q.py"), text)
        .expect("checks");
    assert_eq!(rules(&found), ["unparsed-query"]);
}

fn tree(files: &[(&str, &'static [u8])]) -> Shared {
    let tree = files
        .iter()
        .map(|(path, data)| (PathBuf::from(path), *data))
        .collect();
    Shared(Arc::new(Tree(tree)))
}

fn command(files: &Shared, paths: &[&str], flags: Flags) -> Result<Workspace, String> {
    command_reading(files, paths, flags, true)
}

fn command_reading(
    files: &Shared,
    paths: &[&str],
    flags: Flags,
    parse: bool,
) -> Result<Workspace, String> {
    let mut discovery = Discovery::new(Box::new(files.clone()), &flags.cwd);
    if let Some(fixed) = flags.fixed_discovery() {
        discovery = discovery.fixed(fixed);
    }
    if matches!(flags.configs, Configs::Isolated) {
        discovery = discovery.isolated();
    }
    let options = Options {
        discovery,
        flags,
        version: (3, 14),
        extra_roots: Vec::new(),
        force_exclude: true,
        parse,
    };
    let paths: Vec<PathBuf> = paths.iter().map(PathBuf::from).collect();
    Workspace::open(&paths, files.clone(), options)
}

fn flags(files: &Shared, config_file: Option<&str>, assignments: &[&str]) -> Flags {
    let assignments: Vec<String> = assignments.iter().map(ToString::to_string).collect();
    let severities = vec![("select-star".to_string(), "error".to_string())];
    Flags::new(
        Path::new("/repo"),
        config_file.map(Path::new),
        false,
        &assignments,
        severities,
        files,
    )
    .expect("flags")
}

const COMMAND: &[(&str, &[u8])] = &[
    (
        "/repo/pyproject.toml",
        b"[tool.sqlty]\nschema = \"schema.sql\"\nqueries = [\"sql/*.sql\"]\nextend-exclude = [\"skip\"]\n\n[[tool.sqlty.functions]]\nimport-path = \"app.db.fetch\"\nquery-param = \"query\"\n",
    ),
    ("/repo/app/db.py", b"def fetch(query: str) -> None: ...\n"),
    ("/repo/app/d.py", b"from app.db import fetch\n\nfetch(\"SELECT id FROM users\")\nq = \"--sql\\nSELEC 1\"\nr = \"--sql\\nUPDATE users SET name = NULL\"\n"),
    ("/repo/sub/pyproject.toml", b"[tool.sqlty]\n"),
    ("/repo/schema.sql", b"CREATE TABLE users (id INT NOT NULL, name TEXT);"),
    ("/repo/sql/users.sql", b"-- name: by_id\nSELECT id, name FROM users WHERE id = :id;\n-- name: count\nSELECT count(*) FROM users WHERE id = $1;\n-- name: touch\nUPDATE users SET name = NULL;\n-- name: by_user\nSELECT name FROM users WHERE id = :user.id;\n"),
    ("/repo/sql/notes.txt", b""),
    ("/repo/app/a.py", b"\xef\xbb\xbfq = \"--sql\\nSELECT nope FROM users\"\r\nr = \"--sql\\nSELECT *, id FROM users\"\r\nt = f\"--sql\\nSELECT {1}\"\nu = \"--sql\\nSELECT sum(id) AS total FROM users\"\n"),
    ("/repo/app/b.py", b"from app.a import q\nx = (\n"),
    ("/repo/app/c.py", b"<unreadable>"),
    ("/repo/app/start.py", b"q = \"\x80\""),
    ("/repo/app/continued.py", b"q = \"\xc3(\""),
    ("/repo/app/ended.py", b"q = \"\xc3"),
    ("/repo/app/notes.md", b""),
    ("/repo/skip/s.py", b"q = \"--sql\\nSELECT nope FROM users\"\n"),
];

#[test]
fn reads_the_paths_of_a_command_line() {
    let files = tree(COMMAND);
    let flags = flags(&files, None, &[]);
    let paths = [
        "app",
        "pyproject.toml",
        "sub/pyproject.toml",
        "app/notes.md",
        "app",
        "app/a.py",
        "skip/s.py",
    ];
    let mut workspace = command(&files, &paths, flags).expect("opens");
    let read = ["app/a.py", "app/b.py", "app/d.py", "app/db.py"];
    assert_eq!(workspace.files(), read.map(PathBuf::from));
    let unreadable: Vec<String> = workspace
        .unreadable()
        .iter()
        .map(|(path, why)| format!("{}: {why}", path.display()))
        .collect();
    assert_eq!(
        unreadable,
        [
            "app/c.py: unreadable",
            "app/continued.py: invalid continuation byte at byte 5",
            "app/ended.py: unexpected end of data at byte 5",
            "app/start.py: invalid start byte at byte 5",
        ]
    );
    let text = workspace
        .text(Path::new("app/a.py"))
        .expect("read")
        .to_string();
    assert_eq!(
        workspace.names(Path::new("app/a.py")),
        Some(&["a", "app.a", "repo.app.a"].map(String::from)[..])
    );
    assert!(text.starts_with("q = ") && !text.contains('\r'), "{text:?}");
    workspace.update(Path::new("app/a.py"), &text);
    let found: Vec<_> = workspace
        .check_all()
        .expect("checks")
        .iter()
        .map(|found| rules(found))
        .collect();
    let a = vec![
        "unknown-column",
        "stale-rewrite",
        "fstring-skipped",
        "stale-rewrite",
    ];
    assert_eq!(
        found,
        [a, vec![], vec!["unparsed-query", "missing-where"], vec![]]
    );
    let fixed = workspace.fix_all().expect("fixes");
    assert!(fixed[0].contains("SQL["), "{}", fixed[0]);
    let counts: Vec<Vec<_>> = workspace
        .statistics_all()
        .expect("counts")
        .into_iter()
        .map(|counts| {
            counts
                .into_iter()
                .collect::<BTreeMap<_, _>>()
                .into_iter()
                .collect()
        })
        .collect();
    assert_eq!(
        counts,
        [
            vec![("fstring-skipped", 1), ("partially typed", 1), ("typed", 2)],
            vec![],
            vec![("typed", 1), ("unparsed", 1), ("without rows", 1)],
            vec![],
        ]
    );
    assert_eq!(
        workspace.query_files().expect("lists"),
        [PathBuf::from("sql/users.sql")]
    );
    let explained = workspace
        .explain(Path::new("app/a.py"), 9)
        .expect("explains");
    assert_eq!(
        explained[0],
        "  total: type and nullability by inference rule postgres.aggregate.sum-integers"
    );
    assert_eq!(explained[3], "    Documentation: https://www.postgresql.org/docs/19/functions-aggregate.html#FUNCTIONS-AGGREGATE-TABLE");
    assert_eq!(
        workspace
            .explain(Path::new("app/a.py"), 0)
            .expect("explains"),
        Vec::<String>::new()
    );
    assert_eq!(
        workspace
            .explain(Path::new("app/z.py"), 9)
            .expect("explains"),
        Vec::<String>::new()
    );
    let queries = files.text(Path::new("/repo/sql/users.sql")).expect("text");
    assert_eq!(
        workspace
            .query_types(Path::new("sql/users.sql"), &queries)
            .expect("types"),
        [
            "by_id(id: int) -> tuple[int, str | None]",
            "count($1: int) -> tuple[int]",
            "touch() -> None",
            "by_user(user.id: int) -> tuple[str | None]",
        ]
    );
    assert_eq!(
        workspace
            .format(
                Path::new("app/a.py"),
                "q = \"\"\"--sql\nselect id from users where id=%s\"\"\"\n"
            )
            .expect("formats"),
        "q = \"\"\"--sql\nselect id from users\nwhere id = %s\"\"\"\n"
    );
}

#[test]
fn writes_a_module_as_the_commands_do() {
    let files = tree(COMMAND);
    let mut workspace = command(&files, &["app/b.py"], flags(&files, None, &[])).expect("opens");
    let settings = workspace.settings(Path::new("app/b.py")).expect("settings");
    let text = "q = \"--sql\\nSELECT id FROM users\"\nt = f\"--sql\\nSELECT {1}\"\n";
    let rewritten = (workspace.rewrite(Path::new("app/b.py"), text)).expect("rewrites");
    assert!(rewritten.contains("q = SQL[tuple[int]]("), "{rewritten}");
    assert_eq!(sqlty_project::stripped(&rewritten, &settings), text);
    let formatted = sqlty_project::formatted(
        "q = \"\"\"--sql\nselect 1 from t where b=%s\"\"\"\n",
        &settings,
    );
    assert_eq!(
        formatted,
        "q = \"\"\"--sql\nselect 1 from t\nwhere b = %s\"\"\"\n"
    );
    let skipped = sqlty_project::skipped_strings(text, &settings);
    assert_eq!(rules(&skipped), ["fstring-skipped"]);
    assert_eq!(
        workspace.query_files().expect("lists"),
        Vec::<PathBuf>::new()
    );
}

#[test]
fn a_rewrite_reads_the_imports_that_type_a_field() {
    const APP: &str =
        "from app.ids import Id\ndef by(id: Id):\n    return t\"--sql\\nSELECT {id}::int\"\n";
    const PLAIN: &str = "q = \"--sql\\nSELECT 1\"\n";
    let files = tree(&[
        ("/repo/app/__init__.py", b""),
        ("/repo/app/ids.py", b"type Id = int\n"),
        ("/repo/app/by.py", APP.as_bytes()),
        ("/repo/app/plain.py", PLAIN.as_bytes()),
    ]);
    let expected = "SQLTemplate[tuple[int]](t\"";
    for parse in [false, true] {
        let flags = flags(&files, None, &[]);
        let mut workspace = command_reading(&files, &["app/by.py"], flags, parse).expect("opens");
        let all = workspace.rewrite_all().expect("rewrites");
        assert!(all.iter().any(|text| text.contains(expected)), "{all:?}");
        let buffer = (workspace.rewrite(Path::new("app/by.py"), APP)).expect("rewrites");
        assert!(buffer.contains(expected), "{buffer}");
    }

    let mut workspace =
        command(&files, &["app/plain.py"], flags(&files, None, &[])).expect("opens");
    let all = workspace.rewrite_all().expect("rewrites");
    assert!(
        all.iter().any(|text| text.contains("SQL[tuple[int]](")),
        "{all:?}"
    );
}

#[test]
fn reports_what_the_host_has_not_read() {
    let files = tree(&[
        (
            "/repo/pyproject.toml",
            b"[tool.sqlty]\nschema = \"unread\"\n",
        ),
        ("/repo/unread/x.sql", b""),
    ]);
    let error = command(&files, &["pyproject.toml"], flags(&files, None, &[])).err();
    assert_eq!(error.as_deref(), Some("/repo/unread: not read"));
    let files = tree(&[
        (
            "/repo/pyproject.toml",
            b"[tool.sqlty]\nqueries = \"unread\"\n",
        ),
        ("/repo/q.py", b""),
    ]);
    let mut workspace = command(&files, &["q.py"], flags(&files, None, &[])).expect("opens");
    assert_eq!(
        workspace.query_files().err().as_deref(),
        Some("/repo/unread: not read")
    );
    let files = tree(&[("/repo/app/unread/x.py", b"")]);
    let error = command(&files, &["app"], flags(&files, None, &[])).err();
    assert_eq!(error.as_deref(), Some("/repo/app/unread: not read"));
}

#[test]
fn keeps_what_no_module_refutes() {
    let files = tree(&[
        (
            "/repo/pyproject.toml",
            b"[tool.sqlty]\nschema = \"schema.sql\"\nrules = { redundant-optional = \"warn\" }\n",
        ),
        ("/repo/schema.sql", b"CREATE TABLE users (id INTEGER PRIMARY KEY, name TEXT NOT NULL);"),
        (
            "/repo/q.py",
            b"from typing import TypedDict\n\nfrom sqlty import SQL\n\n\nclass User(TypedDict):\n    id: int\n    name: str | None\n\n\nq = SQL[User](\"--sql\\nSELECT id, name FROM users\")\n",
        ),
    ]);
    let mut workspace = command(&files, &["."], flags(&files, None, &[])).expect("opens");
    assert_eq!(
        rules(&workspace.check_all().expect("checks")[0]),
        ["redundant-optional"]
    );
    let mut named = command(&files, &["q.py"], flags(&files, None, &[])).expect("opens");
    assert_eq!(
        rules(&named.check_all().expect("checks")[0]),
        Vec::<&str>::new()
    );
    let mut walked = command(&files, &[".", "q.py"], flags(&files, None, &[])).expect("opens");
    assert_eq!(
        rules(&walked.check_all().expect("checks")[0]),
        ["redundant-optional"]
    );
}

#[test]
fn reports_paths_it_cannot_read() {
    let files = tree(COMMAND);
    let error = command(&files, &["gone.py"], flags(&files, None, &[])).err();
    assert_eq!(error.as_deref(), Some("path does not exist: gone.py"));
    let files = tree(&[
        (
            "/repo/pyproject.toml",
            b"[tool.sqlty]\nschema = \"none/*.sql\"\nqueries = [\"none/*.sql\"]\n",
        ),
        ("/repo/q.sql", b""),
        ("/repo/sub/q.py", b""),
    ]);
    let mut workspace = command(&files, &["."], flags(&files, None, &[])).expect("opens");
    let warning = "Schema pattern matches no files: none/*.sql";
    assert_eq!(workspace.warnings(), [warning]);
    assert_eq!(
        workspace.query_files().expect("lists"),
        Vec::<PathBuf>::new()
    );
    assert_eq!(workspace.warnings(), Vec::<String>::new());
}

#[test]
fn reads_the_configuration_the_flags_name() {
    let files = tree(&[
        (
            "/repo/pyproject.toml",
            b"[tool.sqlty]\ndialect = \"nope\"\n",
        ),
        (
            "/repo/ci.toml",
            b"dialect = \"mysql\"\nexclude = [\"gen\"]\nschema = \"schema.sql\"\n[databases.logs]\ninclude = [\"logs/**\"]\n",
        ),
        ("/repo/schema.sql", b"CREATE TABLE t (a INT);"),
        ("/repo/q.py", b"q = \"--sql\\nSELECT * FROM t\"\n"),
    ]);
    let mut flags = flags(
        &files,
        Some("ci.toml"),
        &["rules.unknown-column = \"warn\"", "exclude = [\"x\"]"],
    );
    assert_eq!(
        flags.take_discovery().keys().collect::<Vec<_>>(),
        ["exclude"]
    );
    assert_eq!(
        flags
            .fixed_discovery()
            .expect("fixed")
            .keys()
            .collect::<Vec<_>>(),
        ["exclude"]
    );
    flags.dialect = Some("sqlite".to_string());
    flags.schema = Some(toml::Value::Array(vec![toml::Value::String(
        "schema.sql".to_string(),
    )]));
    let mut workspace = command(&files, &["schema.sql", "q.py"], flags).expect("opens");
    assert_eq!(workspace.files(), [PathBuf::from("q.py")]);
    assert_eq!(
        workspace.query_files().expect("lists"),
        Vec::<PathBuf>::new()
    );
    let settings = workspace.settings(Path::new("q.py")).expect("settings");
    assert_eq!(settings.dialect, "sqlite");
    assert_eq!(
        settings.rules.get("unknown-column").map(String::as_str),
        Some("warn")
    );
    assert_eq!(
        settings.rules.get("select-star").map(String::as_str),
        Some("error")
    );
    let isolated =
        Flags::new(Path::new("/repo"), None, true, &[], Vec::new(), &files).expect("flags");
    assert!(isolated.fixed_discovery().is_none());
    let mut workspace = command(&files, &["q.py", "ci.toml"], isolated).expect("opens");
    assert_eq!(
        workspace
            .settings(Path::new("q.py"))
            .expect("settings")
            .dialect,
        "postgres"
    );
}

#[test]
fn reports_flags_it_cannot_take() {
    let files = tree(&[
        ("/repo/sqlty.toml", b"extend = \"gone.toml\"\n"),
        ("/repo/sub/pyproject.toml", b"[tool"),
        ("/repo/sub/q.py", b"x = 1\n"),
        ("/repo/dir/x.py", b""),
    ]);
    let new = |config: Option<&str>, assignments: &[&str], severities: &[(&str, &str)]| {
        let assignments: Vec<String> = assignments.iter().map(ToString::to_string).collect();
        let severities = severities
            .iter()
            .map(|(rule, severity)| (rule.to_string(), severity.to_string()))
            .collect();
        Flags::new(
            Path::new("/repo"),
            config.map(Path::new),
            false,
            &assignments,
            severities,
            &files,
        )
        .err()
    };
    assert_eq!(
        new(Some("gone.toml"), &[], &[]).as_deref(),
        Some("config file does not exist: gone.toml")
    );
    assert_eq!(
        new(Some("/repo/dir"), &[], &[]).as_deref(),
        Some("config path is not a file: /repo/dir")
    );
    assert_eq!(
        new(Some("sub/pyproject.toml"), &[], &[]).map(|error| error.is_empty()),
        Some(false)
    );
    assert_eq!(
        new(None, &[], &[("select-str", "warn")]).as_deref(),
        Some("--warn: unknown rule 'select-str' (did you mean 'select-star'?); run `sqlty rule` for the list")
    );
    let error = new(None, &["import-style = \"nope\""], &[]);
    assert!(error.is_none());
    let flags = Flags::new(
        Path::new("/repo"),
        None,
        false,
        &["import-style = \"nope\"".to_string()],
        Vec::new(),
        &files,
    )
    .expect("flags");
    let error = command(&files, &["sub/q.py"], flags)
        .err()
        .unwrap_or_default();
    assert!(error.starts_with("--config: "), "{error}");
    let flags =
        Flags::new(Path::new("/repo"), None, false, &[], Vec::new(), &files).expect("flags");
    let mut workspace = command(&files, &["sub/q.py"], flags).expect("opens");
    let warnings = workspace.warnings();
    assert!(warnings[0].starts_with("Failed to parse "), "{warnings:?}");
    let flags =
        Flags::new(Path::new("/repo"), None, false, &[], Vec::new(), &files).expect("flags");
    let listed = command(&files, &["sub/pyproject.toml"], flags).expect("opens");
    assert_eq!(listed.files(), Vec::<PathBuf>::new());
    let error = workspace
        .settings(Path::new("dir/x.py"))
        .err()
        .unwrap_or_default();
    assert!(error.contains("gone.toml"), "{error}");
    let flags =
        Flags::new(Path::new("/repo"), None, false, &[], Vec::new(), &files).expect("flags");
    let error = command(&files, &["dir/x.py"], flags)
        .err()
        .unwrap_or_default();
    assert!(error.contains("gone.toml"), "{error}");
    assert!(workspace.check_all().expect("checks")[0].is_empty());
}

#[test]
fn maps_items_on_all_cores() {
    assert_eq!(par_map(&[1, 2, 3], |item| item * 2), [2, 4, 6]);
}

fn disk_project(name: &str, files: &[(&str, &str)]) -> PathBuf {
    let root = std::env::temp_dir().join(format!("sqlty-project-{name}-{}", std::process::id()));
    let _ = fs::remove_dir_all(&root);
    for (path, text) in files {
        let path = root.join(path);
        fs::create_dir_all(path.parent().expect("has a parent")).expect("creates");
        fs::write(path, text).expect("writes");
    }
    root
}

fn open_disk(root: &Path) -> Workspace {
    let options = Options {
        flags: Flags::default(),
        discovery: Discovery::new(Box::new(Disk), root),
        version: (3, 14),
        extra_roots: Vec::new(),
        force_exclude: false,
        parse: true,
    };
    Workspace::open(&[root.to_path_buf()], Shared(Arc::new(Disk)), options).expect("opens")
}

#[test]
fn a_dialect_flag_without_releases_rejects_a_configured_version() {
    let root = disk_project("versioned-flag", &[("sqlty.toml", "version = \">=16\"\n")]);
    let options = Options {
        flags: Flags {
            dialect: Some("cockroachdb".to_string()),
            ..Flags::default()
        },
        discovery: Discovery::new(Box::new(Disk), &root),
        version: (3, 14),
        extra_roots: Vec::new(),
        force_exclude: false,
        parse: true,
    };
    let error = Workspace::open(std::slice::from_ref(&root), Shared(Arc::new(Disk)), options)
        .and_then(|mut workspace| workspace.settings(&root.join("q.py")).map(|_| ()))
        .err();
    assert!(error.is_some_and(|error| {
        error.contains("version is not supported with --dialect cockroachdb")
    }));
    fs::remove_dir_all(&root).expect("removes");
}

#[test]
fn warns_about_the_sqruff_dialect_a_check_ignores() {
    let root = disk_project(
        "sqruff-dialect",
        &[
            ("sqlty.toml", "[rules]\nsqruff = \"warn\"\n"),
            (".sqruff", "[sqruff]\ndialect = mysql\n"),
        ],
    );
    let mut workspace = open_disk(&root);
    let found = workspace
        .check(&root.join("q.py"), "q = \"--sql\\nselect a from t t1\"\n")
        .expect("checks");
    let warnings = workspace.warnings();
    fs::remove_dir_all(&root).expect("removes");
    assert_eq!(rules(&found), ["sqruff"]);
    assert_eq!(
        warnings,
        [format!(
            "{}: sqruff dialect = mysql is ignored; queries are linted as postgres, the dialect \
             of their database",
            root.join(".sqruff").display()
        )]
    );
}

#[test]
fn each_workspace_warns_about_its_own_sqruff_configuration() {
    let root = disk_project(
        "sqruff-own",
        &[
            ("sqlty.toml", "[rules]\nsqruff = \"warn\"\n"),
            (".sqruff", "[sqruff]\ndialect = mysql\n"),
        ],
    );
    let mut checked = open_disk(&root);
    checked
        .check(&root.join("q.py"), "q = \"--sql\\nselect a from t t1\"\n")
        .expect("checks");
    let other = opened(&[("/repo/pyproject.toml", "[tool.sqlty]\n")]);
    let mut reopened = open_disk(&root);
    reopened
        .check(&root.join("q.py"), "q = \"--sql\\nselect a from t\"\n")
        .expect("checks");
    let warned = [other.warnings(), checked.warnings(), reopened.warnings()];
    fs::remove_dir_all(&root).expect("removes");
    let ignored = format!(
        "{}: sqruff dialect = mysql is ignored; queries are linted as postgres, the dialect \
         of their database",
        root.join(".sqruff").display()
    );
    assert_eq!(warned, [vec![], vec![ignored.clone()], vec![ignored]]);
}

#[test]
fn a_database_without_schema_files_has_no_schema_source() {
    let root = disk_project(
        "schema-sources",
        &[
            (
                "pyproject.toml",
                "[tool.sqlty]\nschema = \"db/\"\n\n[tool.sqlty.databases.cache]\ndialect = \"sqlite\"\nschema = []\n",
            ),
            ("db/0001.sql", "CREATE TABLE users (id INT);"),
            ("app/a.py", ""),
        ],
    );
    let sources = open_disk(&root).schema_sources().expect("reads");
    let databases: Vec<_> = sources
        .iter()
        .map(|source| source.database.as_str())
        .collect();
    fs::remove_dir_all(&root).expect("removes");
    assert_eq!(databases, ["default"]);
}

#[test]
fn a_schema_buffer_has_its_tenant_policies_while_it_matches_the_file() {
    let schema = "CREATE TABLE notes (id INT, org_id INT);\nALTER TABLE notes ENABLE ROW LEVEL SECURITY;\nCREATE POLICY t ON notes USING (org_id = current_setting('app.org')::int);\n";
    let root = disk_project(
        "schema-checks",
        &[
            ("sqlty.toml", "schema = \"schema.sql\"\n"),
            ("schema.sql", schema),
        ],
    );
    let mut workspace = open_disk(&root);
    let path = root.join("schema.sql");
    let rules = |text: &str, workspace: &mut Workspace| -> Vec<(String, usize)> {
        let found = workspace.check(&path, text).expect("checks");
        found
            .into_iter()
            .map(|found| (found.rule.name().to_string(), found.line))
            .collect()
    };
    let saved = rules(schema, &mut workspace);
    let edited = rules(&format!("\n{schema}"), &mut workspace);
    fs::remove_dir_all(&root).expect("removes");
    assert_eq!(saved, [("tenant-policy".to_string(), 2)]);
    assert_eq!(edited, []);
}

#[test]
fn schema_diagnostics_are_those_of_the_schema_files_under_the_paths() {
    let rls = "ALTER TABLE notes ENABLE ROW LEVEL SECURITY;\nCREATE POLICY t ON notes USING (org_id = current_setting('app.org')::int);\n";
    let root = disk_project(
        "schema-diagnostics",
        &[
            (
                "sqlty.toml",
                "schema = \"db/\"\n\n[databases.cache]\ndialect = \"sqlite\"\nschema = \"cache.sql\"\n\n[databases.none]\nschema = \"missing.sql\"\n",
            ),
            ("db/1.sql", "CREATE TABLE notes (id INT, org_id INT);\n"),
            ("db/2.sql", rls),
            ("cache.sql", "CREATE TABLE c (id INT);\n"),
            ("app/a.py", ""),
        ],
    );
    let found = |workspace: &mut Workspace| -> Vec<(PathBuf, usize)> {
        let found = workspace.schema_diagnostics().expect("checks");
        found
            .into_iter()
            .map(|(path, diagnostics, _)| (path, diagnostics.len()))
            .collect()
    };
    let mut workspace = open_disk(&root);
    let all = found(&mut workspace);
    let mut app = open_disk(&root.join("app"));
    let none = found(&mut app);
    fs::write(root.join("db/2.sql"), format!("{rls}\n")).expect("writes");
    let changed = found(&mut workspace);
    fs::remove_dir_all(&root).expect("removes");
    let db = fs::canonicalize(std::env::temp_dir())
        .expect("resolves")
        .join(root.file_name().expect("named"))
        .join("db");
    assert_eq!(all, [(db.join("1.sql"), 0), (db.join("2.sql"), 1)]);
    assert_eq!(none, []);
    assert_eq!(changed, []);
}

#[test]
fn files_that_match_the_same_overrides_share_their_settings() {
    let root = disk_project(
        "shared-routes",
        &[
            (
                "pyproject.toml",
                "[tool.sqlty]\n\n[tool.sqlty.databases.logs]\ninclude = [\"logs\"]\n\n[[tool.sqlty.overrides]]\ninclude = [\"app/tests\", \"logs/tests\"]\nrules = { select-star = \"ignore\" }\n",
            ),
            ("app/a.py", ""),
            ("app/b.py", ""),
            ("app/tests/c.py", ""),
            ("app/tests/d.py", ""),
            ("logs/e.py", ""),
            ("logs/tests/f.py", ""),
        ],
    );
    let mut workspace = open_disk(&root);
    let [a, b, c, d, e, f] = [
        "app/a.py",
        "app/b.py",
        "app/tests/c.py",
        "app/tests/d.py",
        "logs/e.py",
        "logs/tests/f.py",
    ]
    .map(|path| workspace.settings(&root.join(path)).expect("settings"));
    fs::remove_dir_all(&root).expect("removes");
    assert!(Arc::ptr_eq(&a, &b) && Arc::ptr_eq(&c, &d));
    assert!(!Arc::ptr_eq(&a, &c) && !Arc::ptr_eq(&a, &e) && !Arc::ptr_eq(&e, &f));
    let ignored = |settings: &Arc<FileSettings>| {
        settings
            .rules
            .get("select-star")
            .is_some_and(|level| level == "ignore")
    };
    assert_eq!([&a, &c, &e, &f].map(ignored), [false, true, false, true]);
}

#[test]
fn a_query_file_has_a_completion_context_when_the_project_names_it() {
    let root = disk_project(
        "query-files",
        &[
            (
                "pyproject.toml",
                "[tool.sqlty]\nschema = [\"a.sql\", \"b.sql\"]\nqueries = [\"queries/\"]\n",
            ),
            ("a.sql", "CREATE TABLE users (id INT);"),
            ("b.sql", "CREATE TABLE orders (id INT);"),
            ("queries/q.sql", "-- name: q\nSELECT 1;\n"),
            ("other.sql", "SELECT 1;\n"),
        ],
    );
    let mut workspace = open_disk(&root);
    let context = workspace.completion(&root.join("queries/q.sql"));
    let other = workspace.completion(&root.join("other.sql"));
    let canonical = root.canonicalize().expect("canonical");
    fs::remove_dir_all(&root).expect("removes");
    let context = context.expect("names q.sql");
    assert!(context.query_format.is_some());
    assert_eq!(
        context.schema_files,
        [(canonical.join("a.sql"), 0), (canonical.join("b.sql"), 29)]
    );
    assert_eq!(
        context.schema_sql.as_deref(),
        Some("CREATE TABLE users (id INT);\nCREATE TABLE orders (id INT);")
    );
    assert!(other.is_none());
}

#[test]
fn an_edit_keeps_the_helpers_of_other_modules_until_a_helper_changes() {
    let mut workspace = opened(&[
        ("/repo/pyproject.toml", "[tool.sqlty]\nschema = \"schema.sql\"\n"),
        ("/repo/schema.sql", "CREATE TABLE users (id INT NOT NULL);"),
        (
            "/repo/db.py",
            "from typing import Annotated, LiteralString\nfrom sqlty import SQL\n\ndef run(query: Annotated[LiteralString, SQL]) -> None: ...\n",
        ),
    ]);
    let (db, other, usage) = (
        Path::new("/repo/db.py"),
        Path::new("/repo/other.py"),
        Path::new("/repo/use.py"),
    );
    let call = "from db import run\n\nrun(\"SELECT nope FROM users\")\n";
    let mut check = |path: &Path, text: &str| rules(&workspace.check(path, text).expect("checks"));
    assert_eq!(check(usage, call), ["unknown-column"]);
    assert!(check(other, "x = 1\n").is_empty());
    assert!(check(other, "x = 2\n").is_empty());
    assert_eq!(check(usage, call), ["unknown-column"]);
    assert!(check(db, "def run(query: str) -> None: ...\n").is_empty());
    assert!(check(usage, call).is_empty());
}

#[test]
fn an_edit_of_an_alias_reaches_the_helpers_that_return_it() {
    let mut workspace = opened(&[
        ("/repo/pyproject.toml", "[tool.sqlty]\nschema = \"schema.sql\"\n"),
        ("/repo/schema.sql", "CREATE TABLE users (nickname TEXT);"),
        (
            "/repo/db.py",
            "from typing import Annotated, LiteralString\nfrom sqlty import SQL\nfrom aliases import Maybe\n\ndef fetch[T](query: Annotated[LiteralString, SQL], form: type[T]) -> Maybe[T]: ...\n",
        ),
    ]);
    let call = "from db import fetch\n\nfetch(\"SELECT nickname FROM users\", str)\n";
    for (alias, reported) in [
        ("T | None", Vec::new()),
        ("list[T]", vec!["nullable-mismatch"]),
        ("T | None", Vec::new()),
    ] {
        let alias = format!("type Maybe[T] = {alias}\n");
        workspace.update(Path::new("/repo/aliases.py"), &alias);
        let found = workspace.check(Path::new("/repo/use.py"), call);
        assert_eq!(rules(&found.expect("checks")), reported);
    }
}

#[test]
fn reads_again_the_files_that_changed_on_the_disk_as_if_opened_again() {
    let root = disk_project(
        "changed",
        &[
            ("pyproject.toml", "[tool.sqlty]\nschema = \"schema.sql\"\n"),
            ("schema.sql", "CREATE TABLE users (id INT NOT NULL);"),
            ("app/a.py", "q = \"--sql\\nSELECT name FROM users\"\n"),
        ],
    );
    let mut workspace = open_disk(&root);
    let mut steps = Vec::new();
    let mut change = |workspace: &mut Workspace, path: &str, text: Option<&str>| {
        let path = root.join(path);
        match text {
            Some(text) => fs::write(&path, text).expect("writes"),
            None => fs::remove_file(&path).expect("removes"),
        }
        workspace.changed().expect("reads");
        let found = |workspace: &mut Workspace| -> Vec<Vec<&'static str>> {
            (workspace.check_all().expect("checks").iter())
                .map(|found| rules(found))
                .collect()
        };
        let mut opened = open_disk(&root);
        let read = (
            workspace.files().to_vec(),
            workspace.unreadable().to_vec(),
            found(workspace),
        );
        let fresh = (
            opened.files().to_vec(),
            opened.unreadable().to_vec(),
            found(&mut opened),
        );
        assert_eq!(read, fresh);
        steps.push((read.1.len(), read.2));
    };
    let unknown = "q = \"--sql\\nSELECT nope FROM users\"\n";
    let names = "CREATE TABLE users (id INT NOT NULL, name TEXT NOT NULL);";
    let excluded = "[tool.sqlty]\nschema = \"schema.sql\"\nextend-exclude = [\"app/a.py\"]\n";
    change(&mut workspace, "schema.sql", Some(names));
    fs::write(root.join("app/a.py"), unknown).expect("writes");
    change(&mut workspace, "schema.sql", Some(names));
    fs::write(root.join("app/c.py"), b"\xff").expect("writes");
    change(&mut workspace, "app/b.py", Some(unknown));
    change(&mut workspace, "pyproject.toml", Some(excluded));
    let helper = "from typing import Annotated, LiteralString\nfrom sqlty import SQL\n\ndef run(query: Annotated[LiteralString, SQL]) -> None: ...\n";
    fs::write(root.join("app/db.py"), helper).expect("writes");
    let call = "from app.db import run\n\nrun(\"SELECT nope FROM users\")\n";
    change(&mut workspace, "app/use.py", Some(call));
    change(&mut workspace, "app/b.py", None);
    fs::remove_dir_all(&root).expect("removes");
    let unknown = vec!["unknown-column"];
    assert_eq!(
        steps,
        [
            (0, vec![vec!["stale-rewrite"]]),
            (0, vec![unknown.clone()]),
            (1, vec![unknown.clone(), unknown.clone()]),
            (1, vec![unknown.clone()]),
            (1, vec![unknown.clone(), vec![], unknown.clone()]),
            (1, vec![vec![], unknown]),
        ]
    );
}

#[test]
fn an_edit_reads_again_a_configured_function_reexported_from_the_edited_module() {
    let mut workspace = opened(&[
        (
            "/repo/pyproject.toml",
            "[tool.sqlty]\nschema = \"schema.sql\"\n\n[[tool.sqlty.functions]]\nimport-path = \"app.api.fetch\"\nquery-param = \"query\"\n",
        ),
        ("/repo/schema.sql", "CREATE TABLE users (id INT NOT NULL);"),
        ("/repo/app/__init__.py", ""),
        ("/repo/app/api.py", "from app.db import fetch\n"),
        ("/repo/app/db.py", "def fetch(query: str, other: str = \"\") -> list: ...\n"),
    ]);
    let usage = Path::new("/repo/app/use.py");
    let call = "from app.api import fetch\n\nfetch(\"SELECT nope FROM users\")\n";
    let found = workspace.check(usage, call).expect("checks");
    assert_eq!(rules(&found), ["unknown-column"]);
    let moved = "def fetch(other: str, query: str = \"\") -> list: ...\n";
    workspace
        .check(Path::new("/repo/app/db.py"), moved)
        .expect("checks");
    assert!(workspace.check(usage, call).expect("checks").is_empty());
}

#[test]
fn an_edit_reads_a_module_name_two_files_share_as_a_fresh_open_does() {
    let api = "def run(query: str) -> None: ...\n";
    let package = "from db import run\n";
    let mut workspace = opened(&[
        ("/repo/pyproject.toml", "[tool.sqlty]\nschema = \"schema.sql\"\n"),
        ("/repo/schema.sql", "CREATE TABLE users (id INT NOT NULL);"),
        (
            "/repo/db.py",
            "from typing import Annotated, LiteralString\nfrom sqlty import SQL\n\ndef run(query: Annotated[LiteralString, SQL]) -> None: ...\n",
        ),
        ("/repo/api.py", api),
        ("/repo/api/__init__.py", package),
    ]);
    let usage = Path::new("/repo/use.py");
    let call = "from api import run\n\nrun(\"SELECT nope FROM users\")\n";
    let fresh = rules(&workspace.check(usage, call).expect("checks"));
    for (path, text) in [("/repo/api/__init__.py", package), ("/repo/api.py", api)] {
        workspace
            .check(Path::new(path), &format!("{text}\n"))
            .expect("checks");
        assert_eq!(
            rules(&workspace.check(usage, call).expect("checks")),
            fresh,
            "{path}"
        );
    }
}

const STDLIB_ROW: &str = "import annotationlib\nfrom typing import TypedDict\nfrom sqlty import SQL\nclass Row(TypedDict):\n    a: annotationlib.Format\nq = SQL[Row](\"--sql\\nSELECT 1::INTEGER AS a\")\n";

#[test]
fn reads_each_file_as_the_python_version_of_its_settings() {
    let root = disk_project(
        "python-version",
        &[
            (
                "pyproject.toml",
                "[tool.sqlty]\npython-version = \"3.13\"\n",
            ),
            ("q.py", STDLIB_ROW),
            (
                "db.py",
                "from typing import Annotated\nfrom sqlty import SQL\ndef run(q: Annotated[str, SQL]): ...\n",
            ),
        ],
    );
    let files = Shared(Arc::new(Disk));
    let opened = |flags: Flags| {
        let options = Options {
            flags,
            discovery: Discovery::new(Box::new(Disk), &root),
            version: (3, 14),
            extra_roots: Vec::new(),
            force_exclude: false,
            parse: true,
        };
        Workspace::open(std::slice::from_ref(&root), files.clone(), options).expect("opens")
    };
    let found = |workspace: &mut Workspace| {
        let q = workspace
            .files()
            .iter()
            .position(|path| path.ends_with("q.py"));
        rules(&workspace.check_all().expect("checks")[q.expect("read")])
    };
    let mut workspace = opened(Flags::default());
    let settings = workspace.settings(&root.join("q.py")).expect("settings");
    assert_eq!(
        (settings.version, settings.version_from),
        ((3, 13), "python-version")
    );
    assert!(found(&mut workspace).is_empty());
    workspace.update(&root.join("q.py"), &format!("{STDLIB_ROW}\n"));
    assert!(found(&mut workspace).is_empty());
    fs::write(root.join("q.py"), format!("{STDLIB_ROW}\n\n")).expect("writes");
    workspace.changed().expect("reads");
    assert!(found(&mut workspace).is_empty());

    let assigned = ["python-version = \"3.14\"".to_string()];
    let flags = Flags::new(&root, None, false, &assigned, Vec::new(), &files).expect("flags");
    let mut workspace = opened(flags);
    let settings = workspace.settings(&root.join("q.py")).expect("settings");
    assert_eq!(settings.version_from, "--config");
    assert_eq!(found(&mut workspace), ["column-type-mismatch"]);

    let flags = Flags {
        python_version: Some((3, 14)),
        ..Flags::default()
    };
    let mut workspace = opened(flags);
    let settings = workspace.settings(&root.join("q.py")).expect("settings");
    assert_eq!(
        (settings.version, settings.version_from),
        ((3, 14), "--python-version")
    );
    assert_eq!(found(&mut workspace), ["column-type-mismatch"]);
    fs::remove_dir_all(&root).expect("removes");
}

#[test]
fn reads_a_path_key_of_the_configuration() {
    let workspace = opened(&[(
        "/repo/pyproject.toml",
        "[tool.sqlty]\nbaseline = \"b.json\"\n",
    )]);
    assert_eq!(
        workspace.configured_path("baseline"),
        Ok(Some(PathBuf::from("/repo/b.json")))
    );
    assert_eq!(project().configured_path("baseline"), Ok(None));
}

#[test]
fn watched_is_the_checked_paths_and_the_directories_of_their_schemas() {
    let mut workspace = opened(&[
        (
            "/repo/pyproject.toml",
            "[tool.sqlty]\nschema = \"db/schema.sql\"\n",
        ),
        (
            "/repo/db/schema.sql",
            "CREATE TABLE users (id INT NOT NULL);",
        ),
        ("/repo/app/q.py", "x = 1\n"),
    ]);
    workspace.check_all().expect("checks");
    assert_eq!(
        workspace.read_files(),
        [PathBuf::from("/repo"), PathBuf::from("/repo/db/schema.sql")]
    );
    assert!(!workspace.excluded(Path::new("/repo/app/q.py")));
    assert_eq!(workspace.watched(), [PathBuf::from("/repo")]);
}

#[test]
fn reread_updates_known_modules_and_leaves_new_ones_to_changed() {
    let root = disk_project(
        "reread",
        &[("pyproject.toml", "[tool.sqlty]\n"), ("q.py", "x = 1\n")],
    );
    let mut workspace = open_disk(&root);
    let q = root.join("q.py");
    assert_eq!(workspace.reread(std::slice::from_ref(&q)), Some(false));
    fs::write(&q, "x = 2\n").expect("writes");
    assert_eq!(workspace.reread(std::slice::from_ref(&q)), Some(true));
    assert_eq!(workspace.text(&q), Some("x = 2\n"));
    let new = root.join("new.py");
    fs::write(&new, "y = 1\n").expect("writes");
    assert_eq!(workspace.reread(&[new]), None);
    #[cfg(unix)]
    {
        std::os::unix::fs::symlink("q.py", root.join("link.py")).expect("links");
        let mut workspace = open_disk(&root);
        fs::write(&q, "x = 3\n").expect("writes");
        assert_eq!(workspace.reread(std::slice::from_ref(&q)), Some(true));
        assert_eq!(workspace.text(&root.join("link.py")), Some("x = 3\n"));
    }
    fs::write(&q, [0xff]).expect("writes");
    assert_eq!(workspace.reread(&[q]), None);
    fs::remove_dir_all(&root).expect("removes");
}

#[test]
fn an_edit_checks_again_the_modules_that_read_it() {
    let mut workspace = opened(&[
        (
            "/repo/pyproject.toml",
            "[tool.sqlty]\nschema = \"schema.sql\"\nrules = { redundant-optional = \"warn\" }\n",
        ),
        (
            "/repo/schema.sql",
            "CREATE TABLE users (id INTEGER NOT NULL, name TEXT NOT NULL);",
        ),
        ("/repo/app/__init__.py", "from .models import User\n"),
        (
            "/repo/app/models.py",
            "from typing import TypedDict\n\n\nclass User(TypedDict):\n    id: int\n    name: str\n",
        ),
        (
            "/repo/app/direct.py",
            "from app.models import User\nfrom sqlty import SQL\n\nq = SQL[User](\"--sql\\nSELECT id, name FROM users\")\n",
        ),
        (
            "/repo/app/relative.py",
            "from . import models\nfrom sqlty import SQL\n\nq = SQL[models.User](\"--sql\\nSELECT id, name FROM users\")\n",
        ),
        (
            "/repo/app/package.py",
            "from app import User\nfrom sqlty import SQL\n\nq = SQL[User](\"--sql\\nSELECT id, name FROM users\")\n",
        ),
        (
            "/repo/app/sibling.py",
            "from . import User\nfrom sqlty import SQL\n\nby_id = SQL[User](\"--sql\\nSELECT id, name FROM users\")\n",
        ),
        ("/repo/lib/rows.py", "from app.models import User as User\n"),
        ("/repo/p1/c1.py", "from lib.rows import User as User\n"),
        ("/repo/p2/c2.py", "from p1.c1 import User as User\n"),
        ("/repo/p3/c3.py", "from p2.c2 import User as User\n"),
        ("/repo/p4/c4.py", "from p3.c3 import User as User\n"),
        (
            "/repo/p5/c5.py",
            "from p4.c4 import User\nfrom sqlty import SQL\n\nby_name = SQL[User](\"--sql\\nSELECT id, name FROM users\")\n",
        ),
        (
            "/repo/svc/q.py",
            "from lib.rows import User\nfrom sqlty import SQL\n\nq = SQL[User](\"--sql\\nSELECT id, name FROM users\")\n",
        ),
        ("/repo/app/other.py", "x = 1\n"),
    ]);
    let found = |workspace: &mut Workspace| {
        let files = workspace.files().to_vec();
        let checked = workspace.check_all().expect("checks");
        files
            .iter()
            .zip(checked)
            .filter(|(_, found)| !found.is_empty())
            .map(|(path, found)| {
                let name = path.file_stem().expect("named").to_string_lossy();
                (name.into_owned(), rules(&found))
            })
            .collect::<BTreeMap<_, _>>()
    };
    assert_eq!(found(&mut workspace), BTreeMap::new());
    let edited = "from typing import TypedDict\n\n\nclass User(TypedDict):\n    id: str\n    name: str | None\n";
    assert!(workspace.update(Path::new("/repo/app/models.py"), edited));
    let both = vec!["column-type-mismatch", "redundant-optional"];
    let expected: BTreeMap<String, Vec<&str>> =
        ["c5", "direct", "package", "q", "relative", "sibling"]
            .into_iter()
            .map(|name| (name.to_string(), both.clone()))
            .collect();
    assert_eq!(found(&mut workspace), expected);
    let nullable = "from app.models import User\nfrom sqlty import SQL\n\nq = SQL[User](\"--sql\\nSELECT 'a' AS id, NULL AS name\")\n";
    assert!(workspace.update(Path::new("/repo/app/other.py"), nullable));
    let refuted = found(&mut workspace);
    assert_eq!(refuted["direct"], ["column-type-mismatch"]);
    assert!(!refuted.contains_key("other"));
    let init =
        "from typing import TypedDict\n\n\nclass User(TypedDict):\n    id: bytes\n    name: str\n";
    assert!(workspace.update(Path::new("/repo/app/__init__.py"), init));
    let redefined = found(&mut workspace);
    assert_eq!(redefined["sibling"], ["column-type-mismatch"]);
    assert_eq!(redefined["relative"], ["column-type-mismatch"]);
}

const OPTIONAL: &[(&str, &str)] = &[
    (
        "/repo/pyproject.toml",
        "[tool.sqlty]\nschema = \"schema.sql\"\nrules = { redundant-optional = \"warn\" }\n",
    ),
    (
        "/repo/schema.sql",
        "CREATE TABLE users (id INTEGER NOT NULL, name TEXT NOT NULL, bio TEXT);",
    ),
    ("/repo/app/__init__.py", "from .models import User\n"),
    (
        "/repo/app/models.py",
        "from typing import TypedDict\n\n\nclass User(TypedDict):\n    id: int | None\n    name: str | None\n",
    ),
    ("/repo/app/named.py", NAMED),
    (
        "/repo/app/maybe.py",
        "from app import User\nfrom sqlty import SQL\n\nq = SQL[User](\"--sql\\nSELECT id, bio AS name FROM users\")\n",
    ),
];

const NAMED: &str = "from app.models import User\nfrom sqlty import SQL\n\nq = SQL[User](\"--sql\\nSELECT id, name FROM users\")\n";

fn messages(found: &[Diagnostic]) -> Vec<&str> {
    found.iter().map(|d| d.message.as_str()).collect()
}

#[test]
fn a_buffer_leaves_out_the_optional_fields_another_module_needs() {
    let mut workspace = opened(OPTIONAL);
    let named = Path::new("/repo/app/named.py");
    let maybe = Path::new("/repo/app/maybe.py");
    let id = "User.id is int | None but query column 'id' is never NULL";
    let name = "User.name is str | None but query column 'name' is never NULL";
    let buffer = workspace.check(named, NAMED).expect("checks");
    assert_eq!(messages(&buffer), [id]);
    let edited = format!("{NAMED}\n");
    let buffer = workspace.check(named, &edited).expect("checks");
    assert_eq!(messages(&buffer), [id]);
    let at = (workspace.files().iter())
        .position(|path| path == named)
        .expect("walked");
    assert_eq!(messages(&workspace.check_all().expect("checks")[at]), [id]);

    let narrowed = workspace
        .text(maybe)
        .expect("read")
        .replace("bio AS name", "name");
    assert_eq!(
        messages(&workspace.check(maybe, &narrowed).expect("checks")),
        [id, name]
    );
    assert_eq!(
        messages(&workspace.check(named, NAMED).expect("checks")),
        [id, name]
    );
    let both = narrowed.replace("SELECT id", "SELECT NULL AS id");
    workspace.check(maybe, &both).expect("checks");
    assert_eq!(
        messages(&workspace.check(named, NAMED).expect("checks")),
        [name]
    );
}

#[test]
fn a_buffer_reads_what_the_module_of_the_row_type_and_a_long_import_chain_need() {
    let models = "from typing import TypedDict\n\nfrom sqlty import SQL\n\n\nclass User(TypedDict):\n    id: int | None\n    name: str | None\n\n\nq = SQL[User](\"--sql\\nSELECT id, bio AS name FROM users\")\n";
    let end = "from c5 import User\nfrom sqlty import SQL\n\nq = SQL[User](\"--sql\\nSELECT NULL AS id, name FROM users\")\n";
    let mut files = OPTIONAL.to_vec();
    files.retain(|(path, _)| !path.ends_with("maybe.py"));
    files.extend([
        ("/repo/c1.py", "from app.models import User as User\n"),
        ("/repo/c2.py", "from c1 import User as User\n"),
        ("/repo/c3.py", "from c2 import User as User\n"),
        ("/repo/c4.py", "from c3 import User as User\n"),
        ("/repo/c5.py", "from c4 import User as User\n"),
        ("/repo/end.py", end),
    ]);
    let mut workspace = opened(&files);
    let named = Path::new("/repo/app/named.py");
    assert_eq!(
        messages(&workspace.check(named, NAMED).expect("checks")),
        ["User.name is str | None but query column 'name' is never NULL"]
    );
    workspace
        .check(Path::new("/repo/app/models.py"), models)
        .expect("checks");
    assert_eq!(
        messages(&workspace.check(named, NAMED).expect("checks")),
        Vec::<&str>::new()
    );
}

#[test]
fn an_open_excluded_file_needs_no_optional_field() {
    let mut files = OPTIONAL.to_vec();
    files.retain(|(path, _)| !path.ends_with("maybe.py") && !path.ends_with("pyproject.toml"));
    files.push((
        "/repo/pyproject.toml",
        "[tool.sqlty]\nschema = \"schema.sql\"\nextend-exclude = [\"gen\"]\nrules = { redundant-optional = \"warn\" }\n",
    ));
    let generated = "from app import User\nfrom sqlty import SQL\n\nq = SQL[User](\"--sql\\nSELECT id, bio AS name FROM users\")\n";
    let mut workspace = opened(&files);
    let named = Path::new("/repo/app/named.py");
    let before = workspace.check(named, NAMED).expect("checks");
    workspace
        .check(Path::new("/repo/gen/x.py"), generated)
        .expect("checks");
    let after = workspace.check(named, NAMED).expect("checks");
    assert_eq!(messages(&before).len(), 2);
    assert_eq!(messages(&after), messages(&before));
}

#[test]
fn a_buffer_keeps_an_optional_field_only_its_own_module_loads() {
    let mut workspace = opened(OPTIONAL);
    let own = "from typing import TypedDict\n\nfrom sqlty import SQL\n\n\nclass Row(TypedDict):\n    id: int | None\n\n\nq = SQL[Row](\"--sql\\nSELECT id FROM users\")\n";
    let found = workspace
        .check(Path::new("/repo/app/own.py"), own)
        .expect("checks");
    assert_eq!(
        messages(&found),
        ["Row.id is int | None but query column 'id' is never NULL"]
    );
}

#[test]
fn a_buffer_leaves_out_the_optional_fields_its_own_other_query_needs() {
    let mut workspace = opened(OPTIONAL);
    let both = format!("{NAMED}r = SQL[User](\"--sql\\nSELECT NULL AS id, name FROM users\")\n");
    let found = workspace
        .check(Path::new("/repo/app/alone.py"), &both)
        .expect("checks");
    assert_eq!(messages(&found), Vec::<&str>::new());
}

#[test]
fn reports_only_what_another_schema_breaks_and_rejects_bad_type_overrides() {
    let files = tree(COMMAND);
    let mut workspace = command(&files, &["app/a.py"], flags(&files, None, &[])).expect("opens");
    let own = workspace.settings(Path::new("app/a.py")).expect("settings");
    let (sql, dialect, types) = own.schema_key();
    assert_eq!(
        sql,
        Some("CREATE TABLE users (id INT NOT NULL, name TEXT);")
    );
    let dropped = "CREATE TABLE users (id INT NOT NULL);";
    let against = FileSettings {
        schema: Some(sqlty_project::load_schema(dropped, dialect, types).expect("loads")),
        ..(*own).clone()
    };
    let found = sqlty_project::breaking(
        "q = \"--sql\\nSELECT id, name, nope FROM users\"\n",
        None,
        None,
        &Checker::of(&own, None),
        &Checker::of(&against, None),
    );
    assert_eq!(
        found.iter().map(|d| d.message.as_str()).collect::<Vec<_>>(),
        ["column `name` does not exist in `users`"]
    );
    let queries = "-- name: one\nSELECT name, nope FROM users;\n";
    let found = sqlty_project::breaking_queries(queries, "queries", &own, &against);
    assert_eq!(
        found.iter().map(|d| d.message.as_str()).collect::<Vec<_>>(),
        ["column `name` does not exist in `users`"]
    );
    let invalid = [("(".to_string(), "int".to_string())];
    let Err(error) = sqlty_project::load_schema(dropped, dialect, &invalid) else {
        panic!("an override of `(` loads");
    };
    assert!(error.starts_with("[tool.sqlty.types]:"), "{error}");
}

#[test]
fn a_database_takes_its_schema_and_migrations_as_a_pair() {
    const EVENTS: &str = "CREATE TABLE events (id INT);";
    const REPLAYED: &str = "CREATE TABLE users (id INT, bio TEXT);";
    let typed = |config: &'static str, assignments: &[&str]| {
        let files = tree(&[
            ("/repo/pyproject.toml", config.as_bytes()),
            ("/repo/schema.sql", b"CREATE TABLE users (id INT);"),
            ("/repo/m/0001.sql", REPLAYED.as_bytes()),
            ("/repo/e/0001.sql", EVENTS.as_bytes()),
            ("/repo/events/q.py", b""),
        ]);
        let flags = flags(&files, None, assignments);
        let mut workspace = command(&files, &["events/q.py"], flags).expect("opens");
        let settings = workspace.settings(Path::new("/repo/events/q.py"));
        let settings = settings.expect("reads");
        let text = |sql: &Option<Arc<str>>| sql.as_deref().map(str::to_string);
        (text(&settings.schema_sql), text(&settings.migrations_sql))
    };
    let own = "[tool.sqlty]\nschema = \"schema.sql\"\n\n[tool.sqlty.databases.events]\ninclude = [\"events/**\"]\nmigrations = \"e/\"\n";
    let events = Some(EVENTS.to_string());
    assert_eq!(typed(own, &[]), (events.clone(), events.clone()));
    let inherited = typed("[tool.sqlty]\nmigrations = \"m/\"\n\n[tool.sqlty.databases.events]\ninclude = [\"events/**\"]\n", &[]);
    assert_eq!(inherited, (Some(REPLAYED.to_string()), None));
    let flagged = typed("[tool.sqlty]\nschema = \"schema.sql\"\n\n[tool.sqlty.databases.events]\ninclude = [\"events/**\"]\n", &["migrations = \"e/\""]);
    assert_eq!(flagged.1, events);
    let replaced = typed(
        "[tool.sqlty]\n\n[tool.sqlty.databases.events]\ninclude = [\"events/**\"]\nmigrations = \"e/\"\n",
        &["migrations = \"m/\""],
    );
    let replayed = Some(REPLAYED.to_string());
    assert_eq!(replaced, (replayed.clone(), replayed));
}

#[test]
fn a_down_section_is_not_replayed_for_types() {
    for key in ["schema", "migrations"] {
        let config: &str = match key {
            "schema" => "[tool.sqlty]\nschema = \"db/\"\n",
            _ => "[tool.sqlty]\nmigrations = \"db/\"\n",
        };
        let mut workspace = opened(&[
            ("/repo/pyproject.toml", config),
            (
                "/repo/db/1.sql",
                "-- +goose Up\nCREATE TABLE teams (id INT);\n-- +goose Down\nDROP TABLE teams;\n",
            ),
            (
                "/repo/db/2.sql",
                "-- migrate:up\nALTER TABLE teams ADD nick TEXT;\n-- migrate:down\nALTER TABLE teams DROP nick;\n",
            ),
            ("/repo/db/3.sql", "CREATE TABLE users (id INT);\n"),
        ]);
        let query = "q = \"--sql\\nSELECT nick FROM teams\"\n";
        let found = workspace
            .check(Path::new("/repo/q.py"), query)
            .expect("checks");
        assert_eq!(rules(&found), ["stale-rewrite"], "{key}");
    }
}

#[test]
fn schema_and_migrations_are_read_in_natural_order() {
    let config = "[tool.sqlty]\nschema = \"db/*.sql\"\nmigrations = \"db/\"\n";
    let mut workspace = opened(&[
        ("/repo/pyproject.toml", config),
        ("/repo/db/V10__b.sql", "CREATE INDEX i ON users (id);"),
        ("/repo/db/V2__a.sql", "CREATE TABLE users (id INT);"),
        ("/repo/db/V1__c.sql", "SELECT 1;"),
        ("/repo/db/x-y/V3__e.sql", "SELECT 1;"),
        ("/repo/db/x/V3__d.sql", "SELECT 1;"),
        ("/repo/app/a.py", ""),
    ]);
    let settings = workspace
        .settings(Path::new("/repo/app/a.py"))
        .expect("reads");
    let names = |files: &[PathBuf]| -> Vec<String> {
        let name = |file: &PathBuf| file.file_name().map(|n| n.to_string_lossy().into_owned());
        files.iter().filter_map(name).collect()
    };
    let ordered = ["V1__c.sql", "V2__a.sql", "V10__b.sql"];
    assert_eq!(names(&settings.schema_files), ordered);
    let nested = [&ordered[..], &["V3__d.sql", "V3__e.sql"]].concat();
    assert_eq!(names(&settings.migration_files), nested);
}

fn open_named(root: &Path, named: &str, parse: bool) -> Workspace {
    open_all_named(root, &[named], parse)
}

fn open_all_named(root: &Path, named: &[&str], parse: bool) -> Workspace {
    let options = Options {
        flags: Flags {
            cwd: root.to_path_buf(),
            ..Flags::default()
        },
        discovery: Discovery::new(Box::new(Disk), root),
        version: (3, 14),
        extra_roots: Vec::new(),
        force_exclude: false,
        parse,
    };
    let paths: Vec<PathBuf> = named.iter().map(|named| root.join(named)).collect();
    Workspace::open(&paths, Shared(Arc::new(Disk)), options).expect("opens")
}

#[test]
fn a_named_file_reads_the_project_modules_it_imports() {
    let user = "from typing import TypedDict\n\nfrom app.use import q\n\n\nclass User(TypedDict):\n    id: str\n";
    let root = disk_project(
        "named-imports",
        &[
            (
                "pyproject.toml",
                "[tool.sqlty]\nschema = \"schema.sql\"\nextend-exclude = [\"skip\"]\n",
            ),
            ("schema.sql", "CREATE TABLE users (id INTEGER NOT NULL);"),
            ("app/__init__.py", ""),
            (
                "app/use.py",
                "import broken\nimport lib.thing\nimport skip.hidden\nimport src.util\nimport util\nfrom sqlty import SQL\n\nfrom .frag import COLS\nfrom app.models import User\n\nq = SQL[User](\"--sql\\nSELECT id FROM users\")\n",
            ),
            ("app/models.py", user),
            ("app/frag.py", "COLS = \"id\"\n"),
            ("lib/thing.py", "x = 1\n"),
            ("src/util.py", "x = 1\n"),
            ("skip/hidden.py", "x = 1\n"),
        ],
    );
    fs::write(root.join("broken.py"), b"\xff").expect("writes");
    let mut workspace = open_named(&root, "app/use.py", true);
    assert_eq!(workspace.files(), [root.join("app/use.py")]);
    let found = |workspace: &mut Workspace| rules(&workspace.check_all().expect("checks")[0]);
    assert_eq!(found(&mut workspace), ["column-type-mismatch"]);
    assert!(!workspace.changed().expect("reads"));
    assert_eq!(found(&mut workspace), ["column-type-mismatch"]);
    fs::write(root.join("app/models.py"), user.replace("str", "int")).expect("writes");
    assert!(workspace.changed().expect("reads"));
    assert_eq!(found(&mut workspace), Vec::<&str>::new());

    let mut text_only = open_named(&root, "app/use.py", false);
    assert_eq!(text_only.files(), [root.join("app/use.py")]);
    assert!(!text_only.changed().expect("reads"));
}

#[test]
fn a_module_added_at_the_root_hides_the_script_folder_of_its_name() {
    let run = "from shared.rows import Row\nfrom sqlty import SQL\n\nq = SQL[Row](\"--sql\\nSELECT id FROM users\")\n";
    let root = disk_project(
        "nested-hidden",
        &[
            ("pyproject.toml", "[tool.sqlty]\nschema = \"schema.sql\"\n"),
            ("schema.sql", "CREATE TABLE users (id INTEGER NOT NULL);"),
            (
                "scripts/shared/rows.py",
                "from typing import NamedTuple\n\nclass Row(NamedTuple):\n    id: str\n",
            ),
            ("scripts/run.py", run),
        ],
    );
    let mut workspace = open_named(&root, ".", true);
    let found = |workspace: &mut Workspace| {
        let found = workspace.check_all().expect("checks");
        found.iter().map(Vec::len).sum::<usize>()
    };
    assert_eq!(found(&mut workspace), 1);
    for added in [
        "shared.py",
        "shared/__init__.py",
        "scripts/shared/__init__.py",
    ] {
        let path = root.join(added);
        fs::create_dir_all(path.parent().expect("inside")).expect("creates");
        fs::write(&path, "").expect("writes");
        assert!(workspace.changed().expect("reads"));
        let expected = usize::from(added.starts_with("scripts"));
        assert_eq!(found(&mut workspace), expected, "{added}");
        fs::remove_file(&path).expect("removes");
        workspace.changed().expect("reads");
        assert_eq!(found(&mut workspace), 1, "without {added}");
    }
    fs::remove_dir_all(&root).expect("removes");
}

const STR_ROW: &str = "from typing import NamedTuple\n\nclass Row(NamedTuple):\n    id: str\n";
const INT_ROW: &str = "from typing import NamedTuple\n\nclass Row(NamedTuple):\n    id: int\n";
const SCRIPT_CONFIG: (&str, &str) = ("pyproject.toml", "[tool.sqlty]\nschema = \"schema.sql\"\n");
const SCRIPT_SCHEMA: (&str, &str) = ("schema.sql", "CREATE TABLE users (id INTEGER NOT NULL);");

fn importing(module: &str) -> String {
    format!("from {module} import Row\nfrom sqlty import SQL\n\nq = SQL[Row](\"--sql\\nSELECT id FROM users\")\n")
}

fn reported(workspace: &mut Workspace) -> usize {
    let found = workspace.check_all().expect("checks");
    found.iter().map(Vec::len).sum()
}

#[test]
fn a_module_that_starts_to_hide_a_script_folder_is_seen_without_being_checked() {
    let root = disk_project(
        "nested-hidden-named",
        &[
            SCRIPT_CONFIG,
            SCRIPT_SCHEMA,
            ("scripts/lib/rows.py", STR_ROW),
            ("scripts/run.py", &importing("lib.rows")),
        ],
    );
    let mut workspace = open_named(&root, "scripts/run.py", true);
    assert_eq!(reported(&mut workspace), 1);
    assert!(!workspace.changed().expect("reads"));
    fs::write(root.join("lib.py"), "").expect("writes");
    assert!(workspace.changed().expect("reads"));
    assert_eq!(reported(&mut workspace), 0);
    fs::remove_dir_all(&root).expect("removes");
}

#[test]
fn an_edited_parent_relative_import_below_a_script_folder_is_followed() {
    let root = disk_project(
        "nested-relative-named",
        &[
            SCRIPT_CONFIG,
            SCRIPT_SCHEMA,
            ("scripts/lib/rows.py", INT_ROW),
            ("scripts/lib/cells.py", STR_ROW),
            ("scripts/lib/sub/api.py", "from ..rows import Row as Row\n"),
            ("scripts/run.py", &importing("lib.sub.api")),
        ],
    );
    let mut workspace = open_named(&root, "scripts/run.py", true);
    assert_eq!(reported(&mut workspace), 0);
    let api = root.join("scripts/lib/sub/api.py");
    fs::write(&api, "from ..cells import Row as Row\n").expect("writes");
    assert_eq!(workspace.reread(&[api]), Some(true));
    assert_eq!(reported(&mut workspace), 1);
    fs::remove_dir_all(&root).expect("removes");
}

#[test]
fn a_folder_with_its_own_configuration_is_imported_from_the_script_above_it() {
    let nested = |file: &str| format!("scripts/{file}");
    let (config, schema) = (SCRIPT_CONFIG.1, SCRIPT_SCHEMA.1);
    let root = disk_project(
        "nested-configured",
        &[
            SCRIPT_CONFIG,
            SCRIPT_SCHEMA,
            (&nested("shared/pyproject.toml"), config),
            (&nested("shared/schema.sql"), schema),
            (&nested("shared/rows.py"), STR_ROW),
            ("shared/__init__.py", ""),
            ("shared/rows.py", INT_ROW),
            (&nested("hidden.py"), &importing("shared.rows")),
            (&nested("lib/pyproject.toml"), config),
            (&nested("lib/schema.sql"), schema),
            (&nested("lib/deep/rows.py"), STR_ROW),
            (&nested("run.py"), &importing("lib.deep.rows")),
        ],
    );
    for (path, expected) in [(".", 1), ("scripts/run.py", 1), ("scripts/hidden.py", 0)] {
        assert_eq!(
            reported(&mut open_named(&root, path, true)),
            expected,
            "{path}"
        );
    }
    fs::remove_dir_all(&root).expect("removes");
}

#[test]
fn a_buffer_agrees_with_check_on_a_row_type_nested_below_a_script_folder() {
    for (file, module) in [("rows.py", "lib.rows"), ("deep/__init__.py", "lib.deep")] {
        agrees_on_a_nested_row_type(file, module);
    }
}

fn agrees_on_a_nested_row_type(file: &str, module: &str) {
    let selecting = |columns: &str| importing(module).replace("SELECT id", columns);
    let (named, maybe) = (
        selecting("SELECT id"),
        selecting("SELECT NULL::INTEGER AS id"),
    );
    let root = disk_project(
        "nested-optional",
        &[
            (
                "pyproject.toml",
                "[tool.sqlty]\nschema = \"schema.sql\"\nrules = { redundant-optional = \"warn\" }\n",
            ),
            SCRIPT_SCHEMA,
            (&format!("scripts/lib/{file}"), &INT_ROW.replace("id: int", "id: int | None")),
            ("scripts/named.py", &named),
            ("scripts/maybe.py", &maybe),
        ],
    );
    let mut workspace = open_named(&root, ".", true);
    let at = |workspace: &Workspace, name: &str| {
        let mut files = workspace.files().iter();
        files
            .find(|path| path.ends_with(name))
            .expect("walked")
            .clone()
    };
    let (path, other) = (at(&workspace, "named.py"), at(&workspace, "maybe.py"));
    assert_eq!(reported(&mut workspace), 0);
    assert_eq!(workspace.check(&path, &named).expect("checks").len(), 0);
    workspace.check(&other, &named).expect("checks");
    assert_eq!(workspace.check(&path, &named).expect("checks").len(), 1);
    assert_eq!(reported(&mut workspace), 2);
    fs::remove_dir_all(&root).expect("removes");
}

#[test]
fn a_named_file_without_a_configuration_reads_its_siblings() {
    let root = disk_project(
        "named-unconfigured",
        &[
            (
                "a.py",
                "from b import Row\nfrom sqlty import SQL\n\nq = SQL[Row](\"--sql\\nSELECT 1::INTEGER AS id\")\n",
            ),
            (
                "b.py",
                "from typing import TypedDict\n\n\nclass Row(TypedDict):\n    id: str\n",
            ),
        ],
    );
    let mut workspace = open_named(&root, "a.py", true);
    assert_eq!(
        rules(&workspace.check_all().expect("checks")[0]),
        ["column-type-mismatch"]
    );
}

#[test]
fn a_named_file_reads_imports_from_the_current_directory_without_a_configuration() {
    let root = disk_project(
        "named-cwd",
        &[
            (
                "pkg/sub/a.py",
                "from pkg.rows import Row\nfrom sqlty import SQL\n\nq = SQL[Row](\"--sql\\nSELECT 1::INTEGER AS id\")\n",
            ),
            (
                "pkg/rows.py",
                "from typing import TypedDict\n\n\nclass Row(TypedDict):\n    id: str\n",
            ),
        ],
    );
    let mut workspace = open_named(&root, "pkg/sub/a.py", true);
    assert_eq!(
        rules(&workspace.check_all().expect("checks")[0]),
        ["column-type-mismatch"]
    );
    assert!(workspace
        .watched()
        .contains(&fs::canonicalize(&root).expect("exists")));
}

#[test]
fn named_files_read_the_same_imports_in_any_order() {
    let run = "from helpers import Row\nfrom sqlty import SQL\n\nq = SQL[Row](\"--sql\\nSELECT 1::INTEGER AS id\")\n";
    let row = |kind: &str| {
        format!("from typing import TypedDict\n\n\nclass Row(TypedDict):\n    id: {kind}\n")
    };
    let (text, number) = (row("str"), row("int"));
    let root = disk_project(
        "named-order",
        &[
            ("scripts/run.py", run),
            ("scripts/helpers.py", &text),
            ("tools/run.py", run),
            ("tools/helpers.py", &number),
        ],
    );
    let reported = |named: &[&str]| {
        let mut workspace = open_all_named(&root, named, true);
        let checked = workspace.check_all().expect("checks");
        let mut found: Vec<String> = (workspace.files().iter())
            .zip(checked)
            .map(|(path, found)| format!("{} {:?}", path.display(), rules(&found)))
            .collect();
        found.sort();
        found
    };
    assert_eq!(
        reported(&["scripts/run.py", "tools/run.py"]),
        reported(&["tools/run.py", "scripts/run.py"])
    );
}

#[test]
fn a_named_file_follows_an_import_added_while_watched() {
    let root = disk_project(
        "named-watch",
        &[
            ("pyproject.toml", "[tool.sqlty]\nschema = \"schema.sql\"\n"),
            ("schema.sql", "CREATE TABLE users (id INTEGER NOT NULL);"),
            ("app/__init__.py", ""),
            ("app/use.py", "x = 1\n"),
            (
                "app/models.py",
                "from typing import TypedDict\n\n\nclass User(TypedDict):\n    id: str\n",
            ),
        ],
    );
    let mut workspace = open_named(&root, "app/use.py", true);
    assert!(workspace.check_all().expect("checks")[0].is_empty());
    let named = root.join("app/use.py");
    fs::write(
        &named,
        "from app.models import User\nfrom sqlty import SQL\n\nq = SQL[User](\"--sql\\nSELECT id FROM users\")\n",
    )
    .expect("writes");
    assert_eq!(workspace.reread(&[named]), Some(true));
    assert_eq!(
        rules(&workspace.check_all().expect("checks")[0]),
        ["column-type-mismatch"]
    );
}

#[test]
fn a_named_file_skips_the_imports_git_ignores() {
    let root = disk_project(
        "named-gitignore",
        &[
            (".git/HEAD", ""),
            (".gitignore", "legacy/\n"),
            ("pyproject.toml", "[tool.sqlty]\nschema = \"schema.sql\"\n"),
            ("schema.sql", "CREATE TABLE users (id INTEGER NOT NULL);"),
            (
                "app.py",
                "from legacy.models import Old\nfrom sqlty import SQL\n\nq = SQL[Old](\"--sql\\nSELECT id FROM users\")\n",
            ),
            ("legacy/__init__.py", ""),
            (
                "legacy/models.py",
                "from typing import TypedDict\n\n\nclass Old(TypedDict):\n    id: str\n",
            ),
        ],
    );
    let mut workspace = open_named(&root, "app.py", true);
    assert!(workspace.check_all().expect("checks")[0].is_empty());
}

#[test]
fn a_named_file_reads_its_imports_by_the_names_a_project_check_gives() {
    let root = disk_project(
        "named-names",
        &[
            ("pyproject.toml", "[tool.sqlty]\nschema = \"schema.sql\"\n"),
            ("schema.sql", "CREATE TABLE users (id INTEGER NOT NULL);"),
            (
                "src/ns/rows.py",
                "from typing import TypedDict\n\n\nclass Row(TypedDict):\n    id: str\n",
            ),
            (
                "app/use.py",
                "from ns.rows import Row\nfrom sqlty import SQL\n\nq = SQL[Row](\"--sql\\nSELECT id FROM users\")\n",
            ),
        ],
    );
    let mut project = open_all_named(&root, &["."], true);
    let whole: Vec<Vec<Diagnostic>> = project.check_all().expect("checks");
    let mut named = open_named(&root, "app/use.py", true);
    let found = named.check_all().expect("checks");
    let at = project
        .files()
        .iter()
        .position(|path| path.ends_with("app/use.py"));
    assert_eq!(at.map(|at| rules(&whole[at])), Some(rules(&found[0])));
}

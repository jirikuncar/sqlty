//! `sqlty service`: the engine for `sqlty-vet`, one JSON request and answer per line.

use std::collections::HashMap;
use std::io::{BufRead, Write};
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::path::Path;
use std::sync::Arc;

use serde::Deserialize;
use serde_json::{json, Map, Value};
use sqlty_project::{Checker, Disk, FileSettings, Workspace};
use sqlty_python::rules::Rule;
use sqlty_sql::analyzer::TypeOverrides;
use sqlty_wasm::declared::Declared;
use sqlty_wasm::Ignored;

type Answered = HashMap<(*const FileSettings, String), (Arc<FileSettings>, Value)>;

#[derive(Deserialize)]
#[serde(tag = "op", rename_all = "lowercase")]
enum Request {
    Query {
        root: String,
        path: String,
        sql: String,
        #[serde(flatten)]
        declared: Box<Declared>,
    },
    Severities {
        root: String,
        path: String,
    },
    Suppress {
        root: String,
        path: String,
        #[serde(flatten)]
        ignored: Ignored,
    },
    Drivers,
}

#[derive(Default)]
struct Projects(HashMap<String, (Result<Workspace, String>, Answered)>);

/// Answer each JSON request line of `input` with one JSON line on `output`, until `input`
/// ends: the engine's answers for `sqlty-vet` (`sqlty service`).
pub fn serve(input: &mut dyn BufRead, output: &mut dyn Write) -> std::io::Result<()> {
    let mut projects = Projects::default();
    let mut line = Vec::new();
    while input.read_until(b'\n', &mut line)? > 0 {
        let answer = serde_json::from_slice::<Request>(&line)
            .map_err(|error| error.to_string())
            .and_then(|request| guarded(|| projects.answer(request)))
            .unwrap_or_else(|error| json!({ "error": error }));
        writeln!(output, "{answer}")?;
        output.flush()?;
        line.clear();
    }
    Ok(())
}

/// What `run` answers, or its error, or the panic it raised as an error with a bug report link.
pub fn guarded(run: impl FnOnce() -> Result<Value, String>) -> Result<Value, String> {
    catch_unwind(AssertUnwindSafe(run)).unwrap_or_else(|payload| {
        let cause = sqlty_python::report::cause(&*payload);
        Err(format!(
            "sqlty crashed: {cause}; please report it at {}",
            sqlty_python::report::issue_url(cause)
        ))
    })
}

impl Projects {
    fn open(&mut self, root: String) -> Result<(&mut Workspace, &mut Answered), String> {
        let (workspace, answered) = self.0.entry(root).or_insert_with_key(|root| {
            let workspace = Workspace::root(Path::new(root), Arc::new(Disk), (3, 14), Vec::new());
            (workspace, Answered::new())
        });
        let workspace = workspace.as_mut().map_err(|error| error.clone())?;
        Ok((workspace, answered))
    }

    fn answer(&mut self, request: Request) -> Result<Value, String> {
        match request {
            Request::Query {
                root,
                path,
                sql,
                declared,
            } => {
                let (workspace, answered) = self.open(root)?;
                query(workspace, answered, &path, &sql, &declared)
            }
            Request::Severities { root, path } => severities(self.open(root)?.0, &path),
            Request::Suppress {
                root,
                path,
                ignored,
            } => {
                let settings = self.open(root)?.0.settings(Path::new(&path))?;
                let rules = Checker::of(&settings, None).rules;
                Ok(sqlty_wasm::suppress(&ignored, &rules))
            }
            Request::Drivers => {
                serde_json::from_str(sqlty_drivers::go_json()).map_err(|error| error.to_string())
            }
        }
    }
}

fn query(
    workspace: &mut Workspace,
    answered: &mut Answered,
    path: &str,
    sql: &str,
    declared: &Declared,
) -> Result<Value, String> {
    let settings = workspace.settings(Path::new(path))?;
    let rules = Checker::of(&settings, None).rules;
    let asked = sqlty_wasm::Asked {
        language: Some(sqlty_wasm::Language::Go),
        overrides: Some(TypeOverrides::new(&settings.types, settings.dialect)?),
        ..sqlty_wasm::Asked::default()
    };
    let schema = settings.schema.as_deref();
    let mut answer =
        sqlty_wasm::declared::ask(declared, sql, settings.dialect, schema, |asked_sql| {
            let query = || sqlty_wasm::query(asked_sql, settings.dialect, schema, &rules, &asked);
            if asked_sql == sql {
                return query();
            }
            answered
                .entry((Arc::as_ptr(&settings), asked_sql.to_string()))
                .or_insert_with(|| (Arc::clone(&settings), query()))
                .1
                .clone()
        });
    if let Some(fields) = answer.as_object_mut() {
        fields.insert("warnings".into(), json!(workspace.warnings()));
    }
    let schema = settings
        .schema
        .as_ref()
        .is_some_and(|schema| !schema.databases().is_some_and(|all| all.absent));
    sqlty_wasm::declared::judge(&mut answer, declared, schema, sql);
    Ok(answer)
}

fn severities(workspace: &mut Workspace, path: &str) -> Result<Value, String> {
    let settings = workspace.settings(Path::new(path))?;
    let rules = Checker::of(&settings, None).rules;
    let named = Rule::ALL.iter().map(|&rule| {
        (
            rule.name().to_string(),
            json!(rules.severity(rule).as_str()),
        )
    });
    let functions = settings
        .functions
        .iter()
        .filter(|function| function.database.is_none())
        .map(
            |function| json!({"import_path": function.import_path, "query_param": function.query}),
        );
    Ok(json!({
        "severities": named.collect::<Map<_, _>>(),
        "functions": functions.collect::<Vec<_>>(),
        "warnings": workspace.warnings(),
    }))
}

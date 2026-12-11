//! The C ABI of the sqlty engine, which the Go module (`go/` in the repository) links.
//!
//! A [`Project`] is the configuration and schemas of a directory tree, read as `sqlty check`
//! reads them; [`sqlty_query`] answers the `query` op of the wasm engine for one query of
//! one file, as JSON. Every string crosses as a pointer and a length of UTF-8.

use std::panic::{catch_unwind, AssertUnwindSafe};
use std::path::Path;
use std::sync::{Arc, Mutex, PoisonError};

use serde_json::{json, Map, Value};
use sqlty_project::{Checker, Disk, Workspace};
use sqlty_python::rules::Rule;
use sqlty_sql::analyzer::TypeOverrides;

/// The configuration and schemas under a directory.
pub struct Project(Mutex<Result<Workspace, String>>);

/// A JSON answer, owned by the engine until [`sqlty_answer_free`].
pub struct Answer(Vec<u8>);

unsafe fn text<'a>(ptr: *const u8, len: usize) -> Result<&'a str, String> {
    if len == 0 {
        return Ok("");
    }
    std::str::from_utf8(unsafe { std::slice::from_raw_parts(ptr, len) })
        .map_err(|error| error.to_string())
}

/// What `run` returns, or why it could not: its error, or the panic it raised, which must
/// not unwind into the caller of a C function.
pub fn guarded<T>(run: impl FnOnce() -> Result<T, String>) -> Result<T, String> {
    catch_unwind(AssertUnwindSafe(run)).unwrap_or_else(|payload| {
        let cause = sqlty_python::report::cause(&*payload);
        Err(format!(
            "sqlty crashed: {cause}; please report it at {}",
            sqlty_python::report::issue_url(cause)
        ))
    })
}

/// The project of the directory `root`: its files are read on demand, the nearest
/// configuration of each, as the language server reads them.
///
/// # Safety
///
/// `root` points at `len` bytes. Close the project with [`sqlty_close`].
#[no_mangle]
pub unsafe extern "C" fn sqlty_open(root: *const u8, len: usize) -> *mut Project {
    let workspace = unsafe { text(root, len) }.and_then(|root| {
        guarded(|| Workspace::root(Path::new(root), Arc::new(Disk), (3, 14), Vec::new()))
    });
    Box::into_raw(Box::new(Project(Mutex::new(workspace))))
}

/// The columns, parameters and diagnostics of `sql`, a query of the file `path`, read with
/// that file's settings: what the wasm engine's `query` op answers, offsets in UTF-16 code
/// units of `sql`, plus `warnings` (what the configuration and schemas could not read, each
/// once per project), and each column's and parameter's `configured`: the type its `types`
/// entry names, by SQL type or by `table.column` for a column, else `null`; `{"error": ...}`
/// when the project or the query could not be read. `declared`, JSON or empty, is the row
/// type and parameters the host declares for the query, judged into `judged` and `scanned`
/// (see [`sqlty_wasm::declared::judge`]).
///
/// # Safety
///
/// `project` comes from [`sqlty_open`]; `path`, `sql` and `declared` point at their lengths
/// of bytes.
/// Free the answer with [`sqlty_answer_free`].
#[no_mangle]
pub unsafe extern "C" fn sqlty_query(
    project: *const Project,
    path: *const u8,
    path_len: usize,
    sql: *const u8,
    sql_len: usize,
    declared: *const u8,
    declared_len: usize,
) -> *mut Answer {
    let request = unsafe {
        text(path, path_len).and_then(|path| {
            let declared = match text(declared, declared_len)? {
                "" => sqlty_wasm::declared::Declared::default(),
                found => serde_json::from_str(found).map_err(|error| error.to_string())?,
            };
            Ok((path, text(sql, sql_len)?, declared))
        })
    };
    answer(
        unsafe { &*project },
        request,
        |workspace, (path, sql, declared)| {
            let settings = workspace.settings(Path::new(path))?;
            let rules = Checker::of(&settings, None).rules;
            let mut answer = sqlty_wasm::query(
                sql,
                settings.dialect,
                settings.schema.as_deref(),
                &rules,
                &sqlty_wasm::Asked {
                    language: Some(sqlty_wasm::Language::Go),
                    ..sqlty_wasm::Asked::default()
                },
            );
            answer["warnings"] = json!(workspace.warnings());
            let own: Vec<(String, String)> = settings
                .types
                .iter()
                .filter(|(key, _)| !key.starts_with(['&', '!']))
                .cloned()
                .collect();
            let overrides = TypeOverrides::new(&own, settings.dialect)?;
            let inferred = sqlty_sql::analyzer::python_types();
            let by_column: Vec<&str> = own
                .iter()
                .filter(|(key, value)| key.contains('.') && !inferred.contains(value.as_str()))
                .map(|(_, value)| value.as_str())
                .collect();
            for column in answer["columns"].as_array_mut().into_iter().flatten() {
                let python = column["python_type"].as_str();
                let by_type = column["sql_type"]
                    .as_str()
                    .and_then(|sql| overrides.for_type(sql));
                let found = by_type
                    .filter(|value| python == Some(value))
                    .or_else(|| python.filter(|python| by_column.contains(python)));
                column["configured"] = json!(found);
            }
            for param in answer["params"].as_array_mut().into_iter().flatten() {
                let found = param["sql_type"]
                    .as_str()
                    .and_then(|sql| overrides.for_type(sql));
                param["configured"] = json!(found);
            }
            let schema = settings
                .schema
                .as_ref()
                .is_some_and(|schema| !schema.databases().is_some_and(|all| all.absent));
            sqlty_wasm::declared::judge(&mut answer, &declared, schema);
            Ok(answer)
        },
    )
}

/// `{"severities": ..., "functions": ..., "warnings": ...}`: the severity of each rule by name
/// in the settings of the file `path`, its top-level `[[functions]]` (`import_path`,
/// `query_param`), and
/// what the configuration and schemas could not read, as
/// [`sqlty_query`] answers it; `{"error": ...}` when the project could not be read.
///
/// # Safety
///
/// `project` comes from [`sqlty_open`]; `path` points at `path_len` bytes. Free the answer
/// with [`sqlty_answer_free`].
#[no_mangle]
pub unsafe extern "C" fn sqlty_severities(
    project: *const Project,
    path: *const u8,
    path_len: usize,
) -> *mut Answer {
    let path = unsafe { text(path, path_len) };
    answer(unsafe { &*project }, path, |workspace, path| {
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
            .map(|function| json!({"import_path": function.import_path, "query_param": function.query}));
        Ok(json!({
            "severities": named.collect::<Map<_, _>>(),
            "functions": functions.collect::<Vec<_>>(),
            "warnings": workspace.warnings(),
        }))
    })
}

/// What the `// sqlty: ignore` comments of the Go file `path` suppress, as the `suppress` op
/// of the wasm engine answers it with that file's settings: `request` is JSON with its
/// `comments`, each `[line, text]`, and the `found` findings, each `[line, rule]`.
///
/// # Safety
///
/// `project` comes from [`sqlty_open`]; `path` and `request` point at their lengths of bytes.
/// Free the answer with [`sqlty_answer_free`].
#[no_mangle]
pub unsafe extern "C" fn sqlty_suppress(
    project: *const Project,
    path: *const u8,
    path_len: usize,
    request: *const u8,
    request_len: usize,
) -> *mut Answer {
    type Pairs = Vec<(usize, String)>;
    let request = unsafe {
        text(path, path_len).and_then(|path| {
            let request: Map<String, Value> = serde_json::from_str(text(request, request_len)?)
                .map_err(|error| error.to_string())?;
            let pairs = |key: &str| -> Result<Pairs, String> {
                serde_json::from_value(request.get(key).cloned().unwrap_or(json!([])))
                    .map_err(|error| error.to_string())
            };
            Ok((path, pairs("comments")?, pairs("found")?))
        })
    };
    answer(
        unsafe { &*project },
        request,
        |workspace, (path, comments, found)| {
            let settings = workspace.settings(Path::new(path))?;
            let rules = Checker::of(&settings, None).rules;
            Ok(sqlty_wasm::suppress(&comments, &found, &rules))
        },
    )
}

fn answer<T>(
    project: &Project,
    request: Result<T, String>,
    run: impl FnOnce(&mut Workspace, T) -> Result<Value, String>,
) -> *mut Answer {
    let answer = request.and_then(|request| {
        let mut workspace = project.0.lock().unwrap_or_else(PoisonError::into_inner);
        let workspace = workspace.as_mut().map_err(|error| error.clone())?;
        guarded(|| run(workspace, request))
    });
    let answer = answer.unwrap_or_else(|error| json!({ "error": error }));
    Box::into_raw(Box::new(Answer(answer.to_string().into_bytes())))
}

/// The bytes of `answer`, and their number in `len`.
///
/// # Safety
///
/// `answer` comes from [`sqlty_query`], [`sqlty_severities`] or [`sqlty_suppress`] and
/// `len` points at a `usize`.
#[no_mangle]
pub unsafe extern "C" fn sqlty_answer_bytes(answer: *const Answer, len: *mut usize) -> *const u8 {
    let answer = unsafe { &*answer };
    unsafe { *len = answer.0.len() };
    answer.0.as_ptr()
}

/// Free an answer of [`sqlty_query`], [`sqlty_severities`] or [`sqlty_suppress`].
///
/// # Safety
///
/// `answer` comes from [`sqlty_query`], [`sqlty_severities`] or [`sqlty_suppress`] and is
/// not used after.
#[no_mangle]
pub unsafe extern "C" fn sqlty_answer_free(answer: *mut Answer) {
    drop(unsafe { Box::from_raw(answer) });
}

/// Close a project of [`sqlty_open`].
///
/// # Safety
///
/// `project` comes from [`sqlty_open`] and is not used after.
#[no_mangle]
pub unsafe extern "C" fn sqlty_close(project: *mut Project) {
    drop(unsafe { Box::from_raw(project) });
}

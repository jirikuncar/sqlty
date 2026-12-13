use std::path::{Path, PathBuf};

use serde_json::{json, Value};
use sqlty_project::Shared;
use sqlty_python::locate;
use sqlty_python::project::Files;
use sqlty_python::rewriter::ImportStyle;
use sqlty_sql::analyzer::CandidateKind;

use crate::args::Common;
use crate::host::Host;
use crate::open::{open_workspace, Opening};
use crate::output::Lines;

const LIMIT: usize = 200;

/// The cursor of `sqlty complete`: a file, a 1-based line and a 1-based column in characters.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Location {
    path: PathBuf,
    line: usize,
    column: usize,
}

/// Reads the `FILE:LINE:COL` of `sqlty complete`, splitting at the last two colons so the
/// path may hold colons.
pub fn location(value: &str) -> Result<Location, String> {
    let invalid = || format!("expected FILE:LINE:COL, got {}", sqlty_project::repr(value));
    let (rest, column) = value.rsplit_once(':').ok_or_else(invalid)?;
    let (path, line) = rest.rsplit_once(':').ok_or_else(invalid)?;
    let number = |text: &str| {
        text.bytes()
            .all(|byte| byte.is_ascii_digit())
            .then(|| text.parse::<usize>().ok())
            .flatten()
    };
    match (path.is_empty(), number(line), number(column)) {
        (false, Some(line), Some(column)) => Ok(Location {
            path: PathBuf::from(path),
            line,
            column,
        }),
        _ => Err(invalid()),
    }
}

/// Print what completes at `location`, read with the settings `check` gives its file and
/// the helpers of `common.paths` (default: `--project`, else the file's directory).
pub fn run(
    host: &mut dyn Host,
    location: &Location,
    mut common: Common,
    severities: Vec<(String, String)>,
    json: bool,
) -> Result<i32, String> {
    let path = &location.path;
    let files = Shared(host.files());
    let absolute = host.cwd().join(path);
    if files.text(&absolute).is_none() || files.canonical(&absolute).is_dir() {
        return Err(format!("{}: no such file", path.display()));
    }
    if common.paths.is_empty() {
        let parent = path
            .parent()
            .filter(|parent| !parent.as_os_str().is_empty());
        let default = common.project.as_deref().or(parent);
        common
            .paths
            .push(default.unwrap_or(Path::new(".")).to_path_buf());
    }
    common.paths.insert(0, path.clone());
    let mut workspace = open_workspace(host, &common, Opening::parsed(severities))?;
    let canonical = files.canonical(&absolute);
    let path = workspace
        .files()
        .iter()
        .find(|file| files.canonical(&host.cwd().join(file)) == canonical)
        .cloned()
        .ok_or_else(|| format!("{}: not a Python file sqlty reads", path.display()))?;
    let text = workspace.text(&path).unwrap_or("").to_string();
    let context = workspace.completion(&path).ok_or("no completion context")?;
    let style = ImportStyle::parse(context.import_style.as_deref()).map_err(|e| e.to_string())?;
    let queries = locate::Queries::new(&text, &style, &context.helper_starts);
    let offset = offset(&text, location.line, location.column);
    let schema = context.schema.as_deref();
    let found = locate::complete(&queries, offset, context.dialect, schema, LIMIT);
    if json {
        let result = found.map_or(Value::Null, |found| {
            let items: Vec<Value> = found
                .candidates
                .into_iter()
                .map(|item| {
                    json!({
                        "label": item.label,
                        "kind": kind(item.kind),
                        "detail": item.detail,
                        "sql_type": item.sql_type,
                        "nullable": item.nullable,
                    })
                })
                .collect();
            let lines = Lines::new(&text);
            json!({
                "start": lines.position(found.replace.start),
                "end": lines.position(found.replace.end),
                "incomplete": found.incomplete,
                "items": items,
            })
        });
        host.out(&format!("{result}\n"));
    } else if let Some(found) = found {
        for item in found.candidates {
            let detail = item.detail.unwrap_or_default().replace('\n', "\\n");
            let fields = [
                item.label.as_str(),
                kind(item.kind),
                &detail,
                item.sql_type.as_deref().unwrap_or(""),
            ];
            host.out(&format!("{}\n", fields.join("\t")));
        }
    }
    Ok(0)
}

fn kind(kind: CandidateKind) -> &'static str {
    match kind {
        CandidateKind::Table => "table",
        CandidateKind::View => "view",
        CandidateKind::Cte => "cte",
        CandidateKind::Column => "column",
        CandidateKind::Join => "join",
        CandidateKind::Function => "function",
        CandidateKind::Keyword => "keyword",
        CandidateKind::Result => "result",
        CandidateKind::Value => "value",
    }
}

fn offset(text: &str, line: usize, column: usize) -> usize {
    let lines = sqlty_python::lines::Lines::new(text);
    let count = lines.line(text.len().saturating_sub(1));
    let line = line.clamp(1, count);
    let start = lines.start(line, text.len());
    let end = lines.start(line + 1, text.len());
    let width: usize = text[start..end]
        .trim_end_matches(['\n', '\r'])
        .chars()
        .take(column.saturating_sub(1))
        .map(char::len_utf8)
        .sum();
    start + width
}

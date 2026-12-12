use std::path::Path;

use serde::Serialize;
use sqlty_python::checker::Diagnostic;
use sqlty_python::rules::{Rule, Severity};

use crate::host::{Host, DOCS_URL};

pub(crate) fn statistics(modules: &[std::collections::HashMap<&'static str, usize>]) -> String {
    let count =
        |name: &str| -> usize { modules.iter().filter_map(|counts| counts.get(name)).sum() };
    let skipped: Vec<(&str, usize)> = [
        Rule::FstringSkipped,
        Rule::TstringSkipped,
        Rule::UncheckedQuery,
        Rule::DynamicQuery,
    ]
    .into_iter()
    .map(|rule| (rule.name(), count(rule.name())))
    .filter(|(_, n)| *n > 0)
    .collect();
    let detail: Vec<String> = skipped
        .iter()
        .map(|(rule, n)| format!("{rule}: {n}"))
        .collect();
    let outcomes = ["typed", "partially typed", "without rows", "unparsed"].map(count);
    let skipped_count: usize = skipped.iter().map(|(_, n)| n).sum();
    let mut line = format!(
        "Queries: {} ({} typed, {} partially typed, {} without rows, {} unparsed, {} skipped)",
        outcomes.iter().sum::<usize>() + skipped_count,
        outcomes[0],
        outcomes[1],
        outcomes[2],
        outcomes[3],
        skipped_count
    );
    if !detail.is_empty() {
        line.push_str(&format!(" ({})", detail.join(", ")));
    }
    let variants = count("variants");
    if variants > 0 {
        line.push_str(&format!(
            "\nVariants: {variants} in {} queries ({} typed, {} partially typed, {} without rows, {} unparsed)",
            count("variant queries"),
            count("variant typed"),
            count("variant partially typed"),
            count("variant without rows"),
            count("variant unparsed")
        ));
    }
    line
}

pub(crate) fn unified_diff(path: &str, old: &str, new: &str) -> String {
    similar::TextDiff::from_lines(old, new)
        .unified_diff()
        .header(path, path)
        .to_string()
}

pub(crate) const BLOCK: usize = 256;

pub(crate) struct Lines<'a> {
    pub(crate) text: &'a str,
    pub(crate) starts: Vec<usize>,
    pub(crate) chars: Vec<usize>,
}

impl<'a> Lines<'a> {
    pub(crate) fn new(text: &'a str) -> Self {
        let bytes = text.as_bytes();
        let mut chars = Vec::with_capacity(bytes.len() / BLOCK + 1);
        let mut count = 0;
        for block in bytes.chunks(BLOCK) {
            chars.push(count);
            count += char_starts(block);
        }
        chars.push(count);
        Lines {
            text,
            starts: sqlty_python::lines::Lines::new(text).into_starts(),
            chars,
        }
    }

    pub(crate) fn position(&self, offset: usize) -> Position {
        let offset = offset.min(self.text.len());
        let line = self.starts.partition_point(|&start| start <= offset);
        let column = self.chars_before(offset) - self.chars_before(self.starts[line - 1]) + 1;
        Position { line, column }
    }

    fn chars_before(&self, offset: usize) -> usize {
        let block = offset / BLOCK;
        self.chars[block] + char_starts(&self.text.as_bytes()[block * BLOCK..offset])
    }
}

pub(crate) fn char_starts(bytes: &[u8]) -> usize {
    bytes.iter().filter(|&&byte| byte & 0xC0 != 0x80).count()
}

#[derive(Clone, Copy, Serialize)]
pub(crate) struct Position {
    pub(crate) line: usize,
    pub(crate) column: usize,
}

#[derive(Serialize)]
pub(crate) struct JsonEdit {
    pub(crate) start: Position,
    pub(crate) end: Position,
    pub(crate) replacement: String,
}

#[derive(Serialize)]
pub(crate) struct JsonRelated {
    pub(crate) message: String,
    pub(crate) start: Position,
    pub(crate) end: Position,
}

#[derive(Serialize)]
pub(crate) struct JsonDiagnostic {
    pub(crate) file: String,
    pub(crate) rule: &'static str,
    pub(crate) message: String,
    pub(crate) severity: &'static str,
    pub(crate) line: usize,
    pub(crate) start: Position,
    pub(crate) end: Position,
    pub(crate) fix: Vec<JsonEdit>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub(crate) related: Vec<JsonRelated>,
    #[serde(flatten, skip_serializing_if = "Option::is_none")]
    pub(crate) breaking: Option<Breaking>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) baselined: Option<bool>,
    #[serde(skip)]
    pub(crate) description: Option<String>,
}

#[derive(Clone, Serialize)]
pub(crate) struct Breaking {
    pub(crate) direction: &'static str,
    pub(crate) against: String,
}

pub(crate) fn json_diagnostic(path: &Path, diag: &Diagnostic, lines: &Lines<'_>) -> JsonDiagnostic {
    JsonDiagnostic {
        file: path.display().to_string(),
        rule: diag.rule.name(),
        message: diag.message.clone(),
        severity: diag.severity.as_str(),
        line: diag.line,
        start: lines.position(diag.span.start),
        end: lines.position(diag.span.end),
        fix: diag
            .fix
            .iter()
            .map(|edit| JsonEdit {
                start: lines.position(edit.range.start),
                end: lines.position(edit.range.end),
                replacement: edit.replacement.clone(),
            })
            .collect(),
        related: diag
            .related
            .iter()
            .map(|related| JsonRelated {
                message: related.message.clone(),
                start: lines.position(related.span.start),
                end: lines.position(related.span.end),
            })
            .collect(),
        breaking: None,
        baselined: None,
        description: None,
    }
}

pub(crate) fn pretty(value: &impl Serialize) -> String {
    let mut out = String::new();
    for char in serde_json::to_string_pretty(value)
        .unwrap_or_default()
        .chars()
    {
        match char.is_ascii() {
            true => out.push(char),
            false => {
                for unit in char.encode_utf16(&mut [0; 2]) {
                    out.push_str(&format!("\\u{unit:04x}"));
                }
            }
        }
    }
    out.push('\n');
    out
}

pub(crate) fn github_annotation(path: &Path, diag: &Diagnostic) -> String {
    let escape = |text: &str, property: bool| {
        let text = text
            .replace('%', "%25")
            .replace('\r', "%0D")
            .replace('\n', "%0A");
        match property {
            true => text.replace(':', "%3A").replace(',', "%2C"),
            false => text,
        }
    };
    let level = if diag.severity == Severity::Error {
        "error"
    } else {
        "warning"
    };
    let file = escape(&path.display().to_string(), true);
    let title = escape(&format!("sqlty {}", diag.rule.name()), true);
    format!(
        "::{level} file={file},line={},title={title}::{}",
        diag.line,
        escape(&diag.message, false)
    )
}

pub(crate) fn level(severity: &str) -> &'static str {
    match severity {
        "error" => "error",
        "warn" => "warning",
        _ => "none",
    }
}

pub(crate) fn sarif_log<'a>(version: &'a str, rows: &'a [JsonDiagnostic]) -> SarifLog<'a> {
    let rules = Rule::ALL
        .iter()
        .map(|rule| SarifRule {
            id: rule.name(),
            short_description: Text {
                text: rule.summary().to_string(),
            },
            help_uri: format!("{DOCS_URL}reference/rules/{}/", rule.name()),
            default_configuration: Level {
                level: level(rule.default_severity().as_str()),
            },
        })
        .collect();
    SarifLog {
        schema: "https://json.schemastore.org/sarif-2.1.0.json",
        version: "2.1.0",
        runs: [SarifRun {
            tool: Tool {
                driver: Driver {
                    name: "sqlty",
                    version,
                    information_uri: DOCS_URL,
                    rules,
                },
            },
            column_kind: "unicodeCodePoints",
            results: rows.iter().map(sarif_result).collect(),
        }],
    }
}

pub(crate) fn sarif_result(row: &JsonDiagnostic) -> SarifResult {
    let uri = match Path::new(&row.file).is_absolute() {
        true => format!(
            "file://{}",
            row.file.replace('%', "%25").replace(' ', "%20")
        ),
        false => row.file.replace('\\', "/"),
    };
    let artifact = || Artifact { uri: uri.clone() };
    let fixes = match row.fix.is_empty() {
        true => Vec::new(),
        false => vec![SarifFix {
            artifact_changes: [ArtifactChange {
                artifact_location: artifact(),
                replacements: row
                    .fix
                    .iter()
                    .map(|edit| Replacement {
                        deleted_region: Region::new(edit.start, edit.end),
                        inserted_content: Text {
                            text: edit.replacement.clone(),
                        },
                    })
                    .collect(),
            }],
        }],
    };
    SarifResult {
        rule_id: row.rule,
        level: level(row.severity),
        message: Text {
            text: row.message.clone(),
        },
        locations: [Location {
            physical_location: PhysicalLocation {
                artifact_location: artifact(),
                region: Region::new(row.start, row.end),
            },
        }],
        fixes,
        related_locations: row
            .related
            .iter()
            .map(|related| RelatedLocation {
                physical_location: PhysicalLocation {
                    artifact_location: artifact(),
                    region: Region::new(related.start, related.end),
                },
                message: Text {
                    text: related.message.clone(),
                },
            })
            .collect(),
        properties: row.breaking.clone(),
        baseline_state: row.baselined.map(|known| match known {
            true => "unchanged",
            false => "new",
        }),
    }
}

#[derive(Serialize)]
pub(crate) struct SarifLog<'a> {
    #[serde(rename = "$schema")]
    pub(crate) schema: &'static str,
    pub(crate) version: &'static str,
    pub(crate) runs: [SarifRun<'a>; 1],
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct SarifRun<'a> {
    pub(crate) tool: Tool<'a>,
    pub(crate) column_kind: &'static str,
    pub(crate) results: Vec<SarifResult>,
}

#[derive(Serialize)]
pub(crate) struct Tool<'a> {
    pub(crate) driver: Driver<'a>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Driver<'a> {
    pub(crate) name: &'static str,
    pub(crate) version: &'a str,
    pub(crate) information_uri: &'static str,
    pub(crate) rules: Vec<SarifRule>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct SarifRule {
    pub(crate) id: &'static str,
    pub(crate) short_description: Text,
    pub(crate) help_uri: String,
    pub(crate) default_configuration: Level,
}

#[derive(Serialize)]
pub(crate) struct Level {
    pub(crate) level: &'static str,
}

#[derive(Serialize)]
pub(crate) struct Text {
    pub(crate) text: String,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct SarifResult {
    pub(crate) rule_id: &'static str,
    pub(crate) level: &'static str,
    pub(crate) message: Text,
    pub(crate) locations: [Location; 1],
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub(crate) fixes: Vec<SarifFix>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub(crate) related_locations: Vec<RelatedLocation>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) properties: Option<Breaking>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) baseline_state: Option<&'static str>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct RelatedLocation {
    pub(crate) physical_location: PhysicalLocation,
    pub(crate) message: Text,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Location {
    pub(crate) physical_location: PhysicalLocation,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct PhysicalLocation {
    pub(crate) artifact_location: Artifact,
    pub(crate) region: Region,
}

#[derive(Serialize)]
pub(crate) struct Artifact {
    pub(crate) uri: String,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Region {
    pub(crate) start_line: usize,
    pub(crate) start_column: usize,
    pub(crate) end_line: usize,
    pub(crate) end_column: usize,
}

impl Region {
    fn new(start: Position, end: Position) -> Self {
        Self {
            start_line: start.line,
            start_column: start.column,
            end_line: end.line,
            end_column: end.column,
        }
    }
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct SarifFix {
    pub(crate) artifact_changes: [ArtifactChange; 1],
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct ArtifactChange {
    pub(crate) artifact_location: Artifact,
    pub(crate) replacements: Vec<Replacement>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Replacement {
    pub(crate) deleted_region: Region,
    pub(crate) inserted_content: Text,
}

#[derive(Serialize)]
pub(crate) struct GitlabIssue {
    description: String,
    check_name: &'static str,
    fingerprint: String,
    severity: &'static str,
    location: GitlabLocation,
}

#[derive(Serialize)]
struct GitlabLocation {
    path: String,
    lines: GitlabLines,
}

#[derive(Serialize)]
struct GitlabLines {
    begin: usize,
}

pub(crate) fn gitlab_report(host: &dyn Host, rows: &[JsonDiagnostic]) -> Vec<GitlabIssue> {
    let cwd = host.cwd();
    let root = host
        .env("CI_PROJECT_DIR")
        .filter(|dir| !dir.is_empty())
        .map_or_else(|| cwd.clone(), |dir| cwd.join(dir));
    let mut seen = std::collections::HashMap::new();
    rows.iter()
        .map(|row| {
            let absolute = normalize(&cwd.join(&row.file));
            let path = absolute
                .strip_prefix(normalize(&root))
                .unwrap_or(&absolute)
                .to_string_lossy()
                .replace('\\', "/");
            let direction = row.breaking.as_ref().map_or("", |found| found.direction);
            let key = format!("{path}\0{}\0{direction}\0{}", row.rule, row.message);
            let repeat: &mut usize = seen.entry(key.clone()).or_default();
            *repeat += 1;
            GitlabIssue {
                description: row
                    .description
                    .clone()
                    .unwrap_or_else(|| row.message.clone()),
                check_name: row.rule,
                fingerprint: fingerprint(&format!("{key}\0{repeat}")),
                severity: match row.severity {
                    "error" => "major",
                    _ => "minor",
                },
                location: GitlabLocation {
                    path,
                    lines: GitlabLines { begin: row.line },
                },
            }
        })
        .collect()
}

pub(crate) fn normalize(path: &Path) -> std::path::PathBuf {
    let mut out = std::path::PathBuf::new();
    for component in path.components() {
        match component {
            std::path::Component::ParentDir => {
                out.pop();
            }
            other => out.push(other),
        }
    }
    out
}

fn fingerprint(text: &str) -> String {
    let hash = text.bytes().fold(0xcbf2_9ce4_8422_2325_u64, |hash, byte| {
        (hash ^ u64::from(byte)).wrapping_mul(0x0100_0000_01b3)
    });
    format!("{hash:016x}")
}

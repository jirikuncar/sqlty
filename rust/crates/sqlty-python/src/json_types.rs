//! What `json-types` writes into a module for JSON columns.
//!
//! `rewrite` types a JSON column `typing.Any`. With `"typing.TypedDict"` or `"sqlty.JSON"`,
//! where the engine knows the shape of the JSON a query builds, the `typing.Any` items of a
//! `SQL[tuple[...]]` annotation become nested types, with a `TypedDict` per object. Each
//! class is written after the imports, below a `# sqlty: generated` line, and `strip` removes
//! them again. With `"sqlty.JSON"`, JSON of unknown shape that psycopg decodes is `sqlty.JSON`.

use std::collections::{HashMap, HashSet};
use std::sync::LazyLock;

use ruff_python_ast::comparable::ComparableStmt;
use ruff_python_ast::{Expr, Stmt};
use ruff_text_size::Ranged;
use sqlty_sql::analyzer::{self, Nullability};
use sqlty_sql::json::{JsonField, JsonShape, JsonValue};
use sqlty_sql::Dialect;
use sqlty_sql::Pattern;

use crate::header::lines_in_strings;
use crate::options::Options;
use crate::params::with_imports;
use crate::scopes::Scan;
use crate::types::extract::class_start;
use crate::types::stdlib::Version;
use crate::types::symbols::Source;
use crate::unparse::{repr_str, unparse};

/// The line above a generated class, so `strip` and a later run tell it from the user's own.
pub const MARKER: &str = "# sqlty: generated";
const ANY: &str = "typing.Any";

/// How `rewrite` types a JSON column: the `json-types` setting.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum JsonTypes {
    /// `typing.Any`, the default.
    #[default]
    Any,
    /// A generated `TypedDict` for an object of known shape, `typing.Any` for the rest.
    TypedDict,
    /// As `TypedDict`, with `sqlty.JSON` for JSON of unknown shape.
    Json,
}

impl JsonTypes {
    /// The values `json-types` takes.
    pub const NAMES: [&str; 3] = ["typing.Any", "typing.TypedDict", "sqlty.JSON"];

    /// The choice a `json-types` value names.
    pub fn parse(name: &str) -> Option<Self> {
        Some(match name {
            "typing.Any" => Self::Any,
            "typing.TypedDict" => Self::TypedDict,
            "sqlty.JSON" => Self::Json,
            _ => return None,
        })
    }
}

fn is_any(item: &Expr, text: &str) -> bool {
    matches!(unparse(item, text).as_str(), ANY | "Any")
}

fn json_name(options: &Options<'_>) -> String {
    match options.style.wrapper_name.rsplit_once('.') {
        Some((module, _)) => format!("{module}.JSON"),
        None => "sqlty.JSON".to_string(),
    }
}

/// `text` with the `typing.Any` row items of JSON columns typed as `json_types` says;
/// unchanged when it does not parse.
pub fn add_json_types(
    text: &str,
    options: &Options<'_>,
    json_types: JsonTypes,
    version: Version,
) -> String {
    if json_types == JsonTypes::Any {
        return text.to_string();
    }
    let Some(source) = Source::new(text, version) else {
        return text.to_string();
    };
    let decodes = json_types == JsonTypes::Json && matches!(options.dialect, Dialect::Postgres(_));
    let unknown = match decodes {
        true => json_name(options),
        false => ANY.to_string(),
    };
    let wrapper = options.style.wrapper_name.as_str();
    let scan = Scan::new(source.body());
    let mut module = Module::new(&source, &unknown);
    let mut edits: Vec<(usize, usize, String)> = Vec::new();
    for &(call, _) in &scan.calls {
        let (Expr::Subscript(func), Some(Expr::StringLiteral(query))) =
            (call.func.as_ref(), call.arguments.args.first())
        else {
            continue;
        };
        if unparse(&func.value, text) != wrapper {
            continue;
        }
        let Expr::Subscript(row) = func.slice.as_ref() else {
            continue;
        };
        if unparse(&row.value, text) != "tuple" {
            continue;
        }
        let items: Vec<&Expr> = match row.slice.as_ref() {
            Expr::Tuple(tuple) => tuple.elts.iter().collect(),
            item => vec![item],
        };
        if !items.iter().any(|item| is_any(item, text)) {
            continue;
        }
        let query = crate::parse::text(query, text);
        let columns = analyzer::analyze_select(&query, options.dialect.name(), options.schema);
        let Some(columns) = columns else {
            continue;
        };
        if columns.len() != items.len() {
            continue;
        }
        for (item, column) in items.into_iter().zip(columns) {
            if !is_any(item, text) {
                continue;
            }
            let is_json = matches!(column.sql_type.as_deref(), Some("JSON" | "JSONB"));
            let nullable = column.nullability == Nullability::Nullable;
            let written = match column.json.filter(|shape| *shape != JsonShape::Any) {
                Some(shape) => {
                    module.type_of(&JsonValue::new(shape, nullable), &pascal(&column.name))
                }
                None if decodes && is_json => unknown.clone(),
                None => continue,
            };
            edits.push((item.start().to_usize(), item.end().to_usize(), written));
        }
    }
    if edits.is_empty() {
        return text.to_string();
    }
    edits.sort();
    let mut edited = text.to_string();
    for (start, end, written) in edits.into_iter().rev() {
        edited.replace_range(start..end, &written);
    }
    let edited = module.with_classes(edited);
    if decodes {
        return with_imports(text, &without_typing_import(edited));
    }
    edited
}

fn without_typing_import(text: String) -> String {
    if text.contains("typing.") {
        return text;
    }
    let mut at = 0;
    for (line, quoted) in lines_in_strings(&text) {
        if !quoted && line.trim_end() == "import typing" {
            let mut kept = text.clone();
            kept.replace_range(at..at + line.len(), "");
            return kept;
        }
        at += line.len();
    }
    text
}

struct Module<'a> {
    source: &'a Source,
    unknown: &'a str,
    taken: HashSet<String>,
    existing: HashMap<String, &'a Stmt>,
    new: Vec<(String, String)>,
}

impl<'a> Module<'a> {
    fn new(source: &'a Source, unknown: &'a str) -> Self {
        let text = &*source.text;
        let lines = &source.lines;
        let generated = |line: usize| {
            line > 1 && {
                let above = &text[lines.start(line - 1, text.len())..lines.start(line, text.len())];
                above.trim_end_matches(['\r', '\n']) == MARKER
            }
        };
        let (mut taken, mut existing) = (HashSet::new(), HashMap::new());
        for stmt in source.body() {
            let targets: &[Expr] = match stmt {
                Stmt::Assign(assign) => &assign.targets,
                Stmt::Delete(delete) => &delete.targets,
                _ => &[],
            };
            let mut names: Vec<String> = targets
                .iter()
                .filter_map(|target| Some(target.as_name_expr()?.id.to_string()))
                .collect();
            let mut start = stmt.start();
            match stmt {
                Stmt::ClassDef(class) => {
                    names.push(class.name.to_string());
                    start = class_start(class, text);
                }
                Stmt::FunctionDef(function) => names.push(function.name.to_string()),
                Stmt::Import(import) => names.extend(import.names.iter().map(local)),
                Stmt::ImportFrom(import) => names.extend(import.names.iter().map(local)),
                _ => {}
            }
            if let Some(first) = names.first().filter(|_| generated(source.line(start))) {
                existing.insert(first.clone(), stmt);
            }
            taken.extend(names);
        }
        Module {
            source,
            unknown,
            taken,
            existing,
            new: Vec::new(),
        }
    }

    fn type_of(&mut self, value: &JsonValue, name: &str) -> String {
        let written = match &value.shape {
            JsonShape::Integer => "int".to_string(),
            JsonShape::Number => "float".to_string(),
            JsonShape::String => "str".to_string(),
            JsonShape::Strings(labels) => {
                let labels: Vec<String> = labels.iter().map(|label| repr_str(label)).collect();
                format!("typing.Literal[{}]", labels.join(", "))
            }
            JsonShape::Integers(labels) => {
                let labels: Vec<String> = labels.iter().map(i64::to_string).collect();
                format!("typing.Literal[{}]", labels.join(", "))
            }
            JsonShape::Boolean => "bool".to_string(),
            JsonShape::Null => "None".to_string(),
            JsonShape::Any | JsonShape::Never => self.unknown.to_string(),
            JsonShape::Array(item) => {
                format!("list[{}]", self.type_of(item, &format!("{name}Item")))
            }
            JsonShape::Map(item) => {
                format!("dict[str, {}]", self.type_of(item, &format!("{name}Value")))
            }
            JsonShape::Object(fields) => self.typed_dict(fields, name),
        };
        let admits_none = written == "None" || (written == self.unknown && written != ANY);
        if value.nullable && !admits_none {
            format!("{written} | None")
        } else {
            written
        }
    }

    fn typed_dict(&mut self, fields: &[JsonField], name: &str) -> String {
        let types: Vec<(&str, String)> = fields
            .iter()
            .map(|field| {
                let written = self.type_of(&field.value, &format!("{name}{}", pascal(&field.name)));
                let written = if field.optional {
                    format!("typing.NotRequired[{written}]")
                } else {
                    written
                };
                (field.name.as_str(), written)
            })
            .collect();
        let candidates =
            std::iter::once(name.to_string()).chain((2..100).map(|n| format!("{name}{n}")));
        for candidate in candidates {
            let code = class(&candidate, &types);
            let written = self.new.iter().find(|(name, _)| *name == candidate);
            if written.is_some_and(|(_, known)| *known == code)
                || self.is_existing(&candidate, &code)
            {
                return candidate;
            }
            if written.is_none() && !self.taken.contains(&candidate) {
                self.new.push((candidate.clone(), code));
                return candidate;
            }
        }
        ANY.to_string()
    }

    fn is_existing(&self, name: &str, code: &str) -> bool {
        let Some(existing) = self.existing.get(name) else {
            return false;
        };
        crate::parse::module(code, self.source.version).is_some_and(|parsed| {
            parsed
                .syntax()
                .body
                .first()
                .is_some_and(|stmt| ComparableStmt::from(stmt) == ComparableStmt::from(*existing))
        })
    }

    fn with_classes(self, mut edited: String) -> String {
        static GROUP: LazyLock<Pattern> = LazyLock::new(|| {
            let block = format!(
                r"{}\r?\n(?:class [^\r\n]*:\r?\n(?:    [^\r\n]*\r?\n)+|[A-Za-z_]\w* = typing\.TypedDict\([^\r\n]*\)\r?\n)",
                regex::escape(MARKER)
            );
            Pattern::from(format!(
                r"(?:\r?\n){{2}}{block}(?:(?:\r?\n){{2}}{block})*(?:\r?\n){{2}}"
            ))
        });
        if self.new.is_empty() {
            return edited;
        }
        let eol = if edited.contains("\r\n") {
            "\r\n"
        } else {
            "\n"
        };
        let blocks: Vec<String> = self
            .new
            .iter()
            .map(|(_, code)| format!("{MARKER}\n{code}"))
            .collect();
        let blocks = blocks.join("\n\n").replace('\n', eol);
        if let Some(group) = GROUP.on(&edited).find_iter(&edited).last() {
            let at = group.end();
            edited.insert_str(at, &format!("{blocks}{eol}{eol}"));
            return edited;
        }
        let text = &*self.source.text;
        let header = self
            .source
            .body()
            .iter()
            .rfind(|stmt| matches!(stmt, Stmt::Import(_) | Stmt::ImportFrom(_)));
        let before = header.map_or(0, |stmt| {
            let line = self
                .source
                .line(stmt.end() - ruff_text_size::TextSize::new(1));
            text[..self.source.lines.start(line + 1, text.len())]
                .chars()
                .count()
        });
        let mut at = edited
            .char_indices()
            .nth(before)
            .map_or(edited.len(), |(at, _)| at);
        if at > 0 && !edited[..at].ends_with('\n') {
            edited.insert_str(at, eol);
            at += eol.len();
        }
        edited.insert_str(at, &format!("{eol}{eol}{blocks}{eol}{eol}"));
        edited
    }
}

fn local(alias: &ruff_python_ast::Alias) -> String {
    let name = alias.asname.as_ref().unwrap_or(&alias.name).as_str();
    name.split('.').next().unwrap_or(name).to_string()
}

fn is_field_name(key: &str) -> bool {
    crate::parse::expression(key).is_some_and(|parsed| {
        let body = &parsed.syntax().body;
        body.is_name_expr() && body.range().len().to_usize() == key.len()
    })
}

fn class(name: &str, fields: &[(&str, String)]) -> String {
    if !fields.is_empty() && fields.iter().all(|(key, _)| is_field_name(key)) {
        let body: String = fields
            .iter()
            .map(|(key, written)| format!("    {key}: {written}\n"))
            .collect();
        return format!("class {name}(typing.TypedDict):\n{body}");
    }
    let items: Vec<String> = fields
        .iter()
        .map(|(key, written)| format!("{}: {written}", repr_str(key)))
        .collect();
    format!(
        "{name} = typing.TypedDict({}, {{{}}})\n",
        repr_str(name),
        items.join(", ")
    )
}

fn pascal(name: &str) -> String {
    let mut written = String::new();
    for word in name
        .split(|c: char| !c.is_ascii_alphanumeric())
        .filter(|word| !word.is_empty())
    {
        let (first, rest) = word.split_at(1);
        written.push_str(&first.to_ascii_uppercase());
        written.push_str(rest);
    }
    if written.is_empty() || written.starts_with(|c: char| c.is_ascii_digit()) {
        written.insert_str(0, "Json");
    }
    written
}

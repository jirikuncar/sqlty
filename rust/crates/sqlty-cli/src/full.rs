use std::ops::Range;
use std::path::Path;

use similar::{ChangeTag, TextDiff};
use sqlty_python::checker::Diagnostic;
use sqlty_python::edit::apply_edits;

use crate::color::Palette;
use crate::output::Lines;

const SHOWN_LINES: usize = 6;

enum Row {
    Arrow(String),
    Gap,
    Source(usize, String),
    Marks(usize, String, bool, String),
    Elided,
    Fix,
    Changed(usize, char, String),
}

pub(crate) fn full(
    header: &str,
    path: &Path,
    diagnostic: &Diagnostic,
    lines: &Lines<'_>,
    palette: Palette,
) -> String {
    let mut rows = Vec::new();
    snippet(&mut rows, ("-->", path), lines, &diagnostic.span, ('^', ""));
    for related in &diagnostic.related {
        let mark = ('-', related.message.as_str());
        snippet(&mut rows, (":::", path), lines, &related.span, mark);
    }
    if !diagnostic.fix.is_empty() {
        fix(&mut rows, lines.text, diagnostic);
    }
    let width = rows
        .iter()
        .filter_map(|row| match row {
            Row::Source(line, _) | Row::Changed(line, _, _) => Some(*line),
            _ => None,
        })
        .max()
        .unwrap_or(1)
        .to_string()
        .len();
    let blank = " ".repeat(width);
    let mut out = format!("{header}\n");
    for row in rows {
        let text = match row {
            Row::Arrow(location) => format!("{blank}{location}"),
            Row::Gap => format!("{blank} |"),
            Row::Source(line, text) => format!("{line:>width$} | {text}"),
            Row::Marks(indent, marks, main, label) => {
                let marks = palette.marks(&marks, main, diagnostic.severity);
                format!("{blank} | {}{marks} {label}", " ".repeat(indent))
            }
            Row::Elided => "...".to_string(),
            Row::Fix => format!("{blank} = fix:"),
            Row::Changed(line, sign, text) => format!("{line:>width$} {sign} {text}"),
        };
        out.push_str(text.trim_end());
        out.push('\n');
    }
    out.push('\n');
    out
}

fn snippet(
    rows: &mut Vec<Row>,
    (arrow, path): (&str, &Path),
    lines: &Lines<'_>,
    span: &Range<usize>,
    (mark, label): (char, &str),
) {
    let start = lines.position(span.start);
    let end = lines.position(span.end);
    let last = match end.line > start.line && end.column == 1 {
        true => end.line - 1,
        false => end.line,
    };
    rows.push(Row::Arrow(format!(
        "{arrow} {}:{}:{}",
        path.display(),
        start.line,
        start.column
    )));
    rows.push(Row::Gap);
    let shown: Vec<usize> = match last - start.line < SHOWN_LINES {
        true => (start.line..=last).collect(),
        false => (start.line..start.line + 3)
            .chain(last - 1..=last)
            .collect(),
    };
    for (at, &line) in shown.iter().enumerate() {
        if at > 0 && shown[at - 1] + 1 != line {
            rows.push(Row::Elided);
        }
        let text = line_text(lines, line);
        let from = if line == start.line { start.column } else { 1 };
        let to = match line == end.line {
            true => end.column,
            false => text.chars().count() + 1,
        };
        let marks = mark.to_string().repeat(to.saturating_sub(from).max(1));
        let label = match line == last {
            true => label.to_string(),
            false => String::new(),
        };
        rows.push(Row::Source(line, text));
        rows.push(Row::Marks(from - 1, marks, mark == '^', label));
    }
}

fn line_text(lines: &Lines<'_>, line: usize) -> String {
    let start = lines.starts[line - 1];
    let end = lines.starts.get(line).copied().unwrap_or(lines.text.len());
    lines.text[start..end]
        .trim_end_matches(['\n', '\r'])
        .replace('\t', " ")
}

fn fix(rows: &mut Vec<Row>, text: &str, diagnostic: &Diagnostic) {
    let (fixed, _) = apply_edits(text, diagnostic.fix.clone());
    let diff = TextDiff::from_lines(text, &fixed);
    rows.push(Row::Fix);
    for change in diff.iter_all_changes() {
        let (line, sign) = match (change.tag(), change.old_index(), change.new_index()) {
            (ChangeTag::Delete, Some(old), _) => (old, '-'),
            (ChangeTag::Insert, _, Some(new)) => (new, '+'),
            _ => continue,
        };
        let value = change
            .value()
            .trim_end_matches(['\n', '\r'])
            .replace('\t', " ");
        rows.push(Row::Changed(line + 1, sign, value));
    }
}

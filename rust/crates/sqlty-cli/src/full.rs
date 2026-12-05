use std::ops::Range;
use std::path::Path;

use similar::{ChangeTag, TextDiff};
use sqlty_python::checker::Diagnostic;
use sqlty_python::edit::{apply_edits, Edit};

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
        fix(&mut rows, lines, diagnostic);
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
    let last = lines
        .position(span.end.saturating_sub(1).max(span.start))
        .line;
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

fn fix(rows: &mut Vec<Row>, lines: &Lines<'_>, diagnostic: &Diagnostic) {
    let mut edits = diagnostic.fix.clone();
    edits.sort_by_key(|edit| (edit.range.start, edit.range.end));
    let line_start = |offset: usize| lines.starts[lines.position(offset).line - 1];
    let line_end = |offset: usize| {
        let line = lines.position(offset).line;
        lines.starts.get(line).copied().unwrap_or(lines.text.len())
    };
    let mut hunks: Vec<(Range<usize>, Vec<Edit>)> = Vec::new();
    for edit in edits {
        let (start, end) = (line_start(edit.range.start), line_end(edit.range.end));
        match hunks.last_mut() {
            Some((range, joined)) if start < range.end => {
                range.end = range.end.max(end);
                joined.push(edit);
            }
            _ => hunks.push((start..end, vec![edit])),
        }
    }
    rows.push(Row::Fix);
    let mut shift: isize = 0;
    for (at, (range, edits)) in hunks.into_iter().enumerate() {
        if at > 0 {
            rows.push(Row::Elided);
        }
        let old = &lines.text[range.clone()];
        let local = edits
            .into_iter()
            .map(|edit| {
                Edit::new(
                    edit.range.start - range.start..edit.range.end - range.start,
                    edit.replacement,
                )
            })
            .collect();
        let (new, _) = apply_edits(old, local);
        let first = lines.position(range.start).line;
        for change in TextDiff::from_lines(old, &new).iter_all_changes() {
            let (line, sign) = match change.tag() {
                ChangeTag::Equal => continue,
                ChangeTag::Delete => (first + change.old_index().unwrap_or(0), '-'),
                ChangeTag::Insert => (
                    first.saturating_add_signed(shift) + change.new_index().unwrap_or(0),
                    '+',
                ),
            };
            let value = change
                .value()
                .trim_end_matches(['\n', '\r'])
                .replace('\t', " ");
            rows.push(Row::Changed(line, sign, value));
        }
        shift += new.lines().count() as isize - old.lines().count() as isize;
    }
}

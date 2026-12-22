//! The sections of goose and dbmate files, by the marker lines those tools read
//! ([goose](https://github.com/pressly/goose/blob/main/internal/sqlparser/parser.go),
//! [dbmate](https://github.com/amacneil/dbmate/blob/main/pkg/dbmate/migration.go)).

use std::borrow::Cow;

#[derive(Clone, Copy, PartialEq)]
enum Tool {
    Goose,
    Dbmate,
}

#[derive(Clone, Copy)]
enum Marker {
    Up,
    Down,
}

/// `sql` with the down sections of a goose or dbmate file blanked: what a deploy runs. Every
/// byte offset and line stays, and the down marker starts with `;`, which ends the statement
/// above it.
///
/// Example:
///
/// ```
/// use sqlty_sql::migrations::up_sections;
///
/// let sql = "-- migrate:up\nSELECT 1\n-- migrate:down\nSELECT 2;\n";
/// let up = "-- migrate:up\nSELECT 1\n;              \n         \n";
/// assert_eq!(up_sections(sql), up);
/// ```
#[must_use]
pub fn up_sections(sql: &str) -> Cow<'_, str> {
    if !sql.contains("+goose") && !sql.contains("migrate:") {
        return Cow::Borrowed(sql);
    }
    let mut tool = None;
    let mut down = false;
    let mut out = String::with_capacity(sql.len());
    for line in sql.split_inclusive('\n') {
        let text = line.trim_end_matches(['\r', '\n']);
        let mut ends = "";
        match (marker(text), tool) {
            (Some((found, Marker::Up)), None) => tool = Some(found),
            (Some((found, kind)), Some(own)) if found == own => {
                let starts = matches!(kind, Marker::Down);
                ends = if starts && !down { ";" } else { "" };
                down = starts;
            }
            _ => {}
        }
        if down {
            out.push_str(ends);
            out.extend(std::iter::repeat_n(' ', text.len() - ends.len()));
            out.push_str(line.strip_prefix(text).unwrap_or_default());
        } else {
            out.push_str(line);
        }
    }
    Cow::Owned(out)
}

fn marker(line: &str) -> Option<(Tool, Marker)> {
    goose(line)
        .map(|marker| (Tool::Goose, marker))
        .or_else(|| dbmate(line).map(|marker| (Tool::Dbmate, marker)))
}

fn goose(line: &str) -> Option<Marker> {
    if !line.starts_with("--") || !line.contains("+goose") {
        return None;
    }
    let command = line.replace("--", "").replacen("+goose", "", 1);
    match command.trim() {
        up if up.eq_ignore_ascii_case("up") => Some(Marker::Up),
        down if down.eq_ignore_ascii_case("down") => Some(Marker::Down),
        _ => None,
    }
}

fn dbmate(line: &str) -> Option<Marker> {
    let space = |c: char| c.is_ascii_whitespace();
    let command = line
        .trim_start_matches('\u{feff}')
        .strip_prefix("--")?
        .trim_start_matches(space)
        .strip_prefix("migrate:")?;
    let word = command.split(space).next()?;
    match word {
        "up" => Some(Marker::Up),
        "down" => Some(Marker::Down),
        _ => None,
    }
}

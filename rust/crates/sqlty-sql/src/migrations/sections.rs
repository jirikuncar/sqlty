use std::borrow::Cow;

use crate::ddl;

/// A migration tool whose files carry no marker of it, as `migration-tool` names it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MigrationTool {
    /// [sqlx](https://github.com/launchbadge/sqlx) `migrate`.
    Sqlx,
    /// [golang-migrate](https://github.com/golang-migrate/migrate).
    GolangMigrate,
}

impl MigrationTool {
    /// The values `migration-tool` takes.
    pub const NAMES: [&'static str; 2] = ["sqlx", "golang-migrate"];

    /// The tool `name` names, one of [`MigrationTool::NAMES`].
    ///
    /// Example:
    ///
    /// ```
    /// use sqlty_sql::migrations::MigrationTool;
    ///
    /// assert_eq!(MigrationTool::parse("sqlx"), Some(MigrationTool::Sqlx));
    /// assert_eq!(MigrationTool::parse("goose"), None);
    /// ```
    #[must_use]
    pub fn parse(name: &str) -> Option<Self> {
        [Self::Sqlx, Self::GolangMigrate]
            .into_iter()
            .zip(Self::NAMES)
            .find_map(|(tool, own)| (own == name).then_some(tool))
    }
}

#[derive(Clone, Copy, PartialEq)]
enum Runner {
    Goose,
    Dbmate,
    Sqlx,
    GolangMigrate,
}

#[derive(Clone, Copy, PartialEq)]
enum Way {
    Statements,
    Transaction,
    OneQuery,
}

#[derive(Clone, Copy)]
enum Marker<'a> {
    Up(&'a str),
    Down,
    NoTransaction,
}

pub(super) struct Section {
    pub(super) start: usize,
    pub(super) transaction: bool,
    pub(super) remedy: Option<&'static str>,
    pub(super) one_query: bool,
    pub(super) sent_together: bool,
    pub(super) lone_query: bool,
}

const GOOSE_TRANSACTION: (Runner, Way) = (Runner::Goose, Way::Transaction);

pub(super) fn sections(sql: &str, up: &str, tool: Option<MigrationTool>) -> Vec<Section> {
    let mut parts = marked(sql);
    if parts.is_empty() {
        let no_transaction = sql.starts_with("-- no-transaction");
        let part = match tool {
            Some(MigrationTool::Sqlx) if no_transaction => Some((Runner::Sqlx, Way::OneQuery)),
            Some(MigrationTool::Sqlx) => Some((Runner::Sqlx, Way::Transaction)),
            Some(MigrationTool::GolangMigrate) => Some((Runner::GolangMigrate, Way::OneQuery)),
            None => None,
        };
        parts.extend(part.map(|(runner, way)| (0, runner, way)));
    }
    let ends: Vec<usize> = parts.iter().skip(1).map(|(start, ..)| *start).collect();
    let ends = ends.into_iter().chain([up.len()]);
    parts
        .into_iter()
        .zip(ends)
        .map(|((start, runner, way), end)| {
            let one_query = way != Way::Statements && (runner, way) != GOOSE_TRANSACTION && {
                let text = up.get(start..end).unwrap_or_default();
                ddl::statements(text, false).nth(1).is_some()
            };
            let block = || {
                let text = sql.get(start..end).unwrap_or_default();
                text.lines().any(|line| said(line, "StatementBegin"))
            };
            let transaction = way == Way::Transaction || one_query;
            Section {
                start,
                transaction,
                remedy: transaction.then(|| remedy(runner, way)),
                one_query,
                sent_together: runner == Runner::Goose && way == Way::OneQuery,
                lone_query: way == Way::OneQuery
                    && !one_query
                    && (runner != Runner::Goose || block()),
            }
        })
        .collect()
}

fn remedy(runner: Runner, way: Way) -> &'static str {
    match (runner, way) {
        (Runner::Goose, Way::Transaction) => {
            "goose runs this file in a transaction: add `-- +goose NO TRANSACTION`"
        }
        (Runner::Goose, _) => {
            "goose sends these statements as one query, which runs as a transaction: end each with `;` at the end of its line, outside `StatementBegin`"
        }
        (Runner::Dbmate, Way::Transaction) => {
            "dbmate runs this section in a transaction: move the statement to a file of its own marked `-- migrate:up transaction:false`"
        }
        (Runner::Dbmate, _) => {
            "dbmate sends this section as one query, which runs as a transaction: keep the statement alone in its file"
        }
        (Runner::Sqlx, Way::Transaction) => {
            "sqlx runs this file in a transaction: move the statement to a file of its own that starts with `-- no-transaction`"
        }
        (Runner::Sqlx, _) => {
            "sqlx sends this file as one query, which runs as a transaction: keep the statement alone in its file"
        }
        (Runner::GolangMigrate, _) => {
            "golang-migrate sends this file as one query, which runs as a transaction: keep the statement alone in its file"
        }
    }
}

fn marked(sql: &str) -> Vec<(usize, Runner, Way)> {
    let mut parts: Vec<(usize, Runner, Way)> = Vec::new();
    if !sql.contains("+goose") && !sql.contains("migrate:") {
        return parts;
    }
    let mut start = 0;
    let mut no_transaction = false;
    for line in sql.split_inclusive('\n') {
        let at = start;
        start += line.len();
        let goose = |first: &(usize, Runner, Way)| first.1 == Runner::Goose;
        match marker(line.trim_end_matches(['\r', '\n'])) {
            Some((Runner::Goose, Marker::NoTransaction)) => no_transaction = true,
            Some((Runner::Goose, Marker::Up(_))) if parts.is_empty() => {
                parts.push((0, Runner::Goose, Way::Transaction));
            }
            Some((Runner::Dbmate, Marker::Up(options))) if !parts.first().is_some_and(goose) => {
                let way = match options.split_ascii_whitespace().any(is_no_transaction) {
                    true => Way::OneQuery,
                    false => Way::Transaction,
                };
                let at = if parts.is_empty() { 0 } else { at };
                parts.push((at, Runner::Dbmate, way));
            }
            _ => {}
        }
    }
    if let Some((_, Runner::Goose, _)) = parts.first() {
        if no_transaction {
            parts.clear();
        }
        parts.extend(sent_by_goose(sql));
    }
    parts
}

fn sent_by_goose(sql: &str) -> Vec<(usize, Runner, Way)> {
    let mut parts = vec![(0, Runner::Goose, Way::OneQuery)];
    let mut end = 0;
    let mut block = false;
    for line in sql.split_inclusive('\n') {
        end += line.len();
        let closes = said(line, "StatementEnd");
        block = (block || said(line, "StatementBegin")) && !closes;
        if closes || (!block && ends_statement(line)) {
            parts.push((end, Runner::Goose, Way::OneQuery));
        }
    }
    parts
}

fn said(line: &str, word: &str) -> bool {
    goose_command(line.trim_end_matches(['\r', '\n']))
        .is_some_and(|command| command.trim().eq_ignore_ascii_case(word))
}

fn ends_statement(line: &str) -> bool {
    line.split_whitespace()
        .take_while(|word| !word.starts_with("--"))
        .last()
        .is_some_and(|word| word.ends_with(';'))
}

fn is_no_transaction(option: &str) -> bool {
    option == "transaction:false"
}

/// `sql` with the down sections and up markers of a goose or dbmate file blanked: what a
/// deploy runs, which reads the same when joined to other files. Every byte offset and line
/// stays, and the down marker starts with `;`, which ends the statement above it. The markers are read as
/// [goose](https://github.com/pressly/goose/blob/main/internal/sqlparser/parser.go) and
/// [dbmate](https://github.com/amacneil/dbmate/blob/main/pkg/dbmate/migration.go) read them.
///
/// Example:
///
/// ```
/// use sqlty_sql::migrations::up_sections;
///
/// let sql = "-- migrate:up\nSELECT 1\n-- migrate:down\nSELECT 2;\n";
/// let up = "             \nSELECT 1\n;              \n         \n";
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
        let found = marker(text);
        let up = matches!(found, Some((_, Marker::Up(_))));
        match (found, tool) {
            (Some((found, Marker::Up(_))), None) => tool = Some(found),
            (Some((found, kind @ (Marker::Up(_) | Marker::Down))), Some(own)) if found == own => {
                let starts = matches!(kind, Marker::Down);
                ends = if starts && !down { ";" } else { "" };
                down = starts;
            }
            _ => {}
        }
        if down || up {
            out.push_str(ends);
            out.extend(std::iter::repeat_n(' ', text.len() - ends.len()));
            out.push_str(line.strip_prefix(text).unwrap_or_default());
        } else {
            out.push_str(line);
        }
    }
    Cow::Owned(out)
}

fn marker(line: &str) -> Option<(Runner, Marker<'_>)> {
    goose(line)
        .map(|marker| (Runner::Goose, marker))
        .or_else(|| dbmate(line).map(|marker| (Runner::Dbmate, marker)))
}

fn goose_command(line: &str) -> Option<String> {
    (line.starts_with("--") && line.contains("+goose"))
        .then(|| line.replace("--", "").replacen("+goose", "", 1))
}

fn goose(line: &str) -> Option<Marker<'_>> {
    match goose_command(line)?.trim() {
        up if up.eq_ignore_ascii_case("up") => Some(Marker::Up("")),
        down if down.eq_ignore_ascii_case("down") => Some(Marker::Down),
        none if none.eq_ignore_ascii_case("no transaction") => Some(Marker::NoTransaction),
        _ => None,
    }
}

fn dbmate(line: &str) -> Option<Marker<'_>> {
    let space = |c: char| c.is_ascii_whitespace();
    let command = line
        .trim_start_matches('\u{feff}')
        .strip_prefix("--")?
        .trim_start_matches(space)
        .strip_prefix("migrate:")?;
    let (word, options) = command.split_once(space).unwrap_or((command, ""));
    match word {
        "up" => Some(Marker::Up(options)),
        "down" => Some(Marker::Down),
        _ => None,
    }
}

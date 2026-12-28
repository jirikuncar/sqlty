use std::ops::Range;

use sqlparser::ast::{AlterTableOperation, Statement, TableConstraint, TruncateTableTarget};

use super::{fold_token, key, lock_timeout_ms, qualify, token_name, Finding, Model, Rule, Session};
use crate::analyzer::{spelled, SqlDialect};
use crate::ddl::{quote, Piece};

const RESERVED: &str = "\
    all analyse analyze and any array as asc asymmetric authorization binary both case \
    cast check collate collation column concurrently constraint create cross \
    current_catalog current_date current_role current_schema current_time \
    current_timestamp current_user default deferrable desc distinct do else end except \
    false fetch for foreign freeze from full grant group having ilike in initially inner \
    intersect into is isnull join lateral leading left like limit localtime localtimestamp \
    natural not notnull null offset on only or order outer overlaps placing primary \
    references returning right select session_user similar some symmetric system_user \
    table tablesample then to trailing true union unique user using variadic verbose when \
    where window with";

type Edit = (Range<usize>, String);
type Located<'a> = (usize, &'a str);

pub(super) struct Fixer<'a> {
    pub(super) model: &'a Model,
    pub(super) sql: &'a str,
    pub(super) span: &'a Range<usize>,
    pub(super) parsed: Option<&'a Statement>,
    pub(super) refused: bool,
    pub(super) lead: Vec<Piece<'a>>,
    pub(super) words: Vec<Located<'a>>,
}

pub(super) fn is_fixable(finding: &Finding) -> bool {
    matches!(
        finding.rule,
        Rule::MissingConcurrently
            | Rule::ConcurrentIndexIfNotExists
            | Rule::ConstraintScan
            | Rule::MissingLockTimeout
            | Rule::TruncateCascade
    )
}

impl Fixer<'_> {
    pub(super) fn fix(
        &self,
        session: &mut Session,
        found: &mut [Finding],
        from: usize,
        waits: bool,
    ) {
        let mut scanned = false;
        let (mut timeout, mut concurrent) = (None, false);
        for (at, finding) in found.iter_mut().enumerate().skip(from) {
            let first = finding.rule != Rule::ConstraintScan || !scanned;
            scanned |= finding.rule == Rule::ConstraintScan;
            timeout = timeout.or((finding.rule == Rule::MissingLockTimeout).then_some(at));
            let fix = match finding.rule {
                Rule::MissingConcurrently | Rule::ConcurrentIndexIfNotExists => {
                    self.concurrently(session)
                }
                Rule::ConstraintScan if first => self.not_valid(session),
                Rule::TruncateCascade => self.truncate(),
                _ => continue,
            };
            finding.fix = fix.unwrap_or_default();
            concurrent |= finding.rule == Rule::MissingConcurrently && !finding.fix.is_empty();
        }
        session.reported_timeout = session.reported_timeout.or(timeout);
        let mut own = found.iter().skip(from);
        let alone = session.lone_query && own.any(|own| own.rule == Rule::MissingConcurrently);
        if !waits || alone || (concurrent && timeout.is_none()) {
            return;
        }
        let reported = session.reported_timeout.and_then(|at| found.get_mut(at));
        if let Some((finding, edit)) = reported.zip(self.lock_timeout(session)) {
            finding.fix.push(edit);
            session.lower_timeout();
        }
    }

    fn concurrently(&self, session: &Session) -> Option<Vec<Edit>> {
        if session.transaction {
            return None;
        }
        match (self.is(0, "create"), self.is(1, "index")) {
            (true, true) => self.create_index(session, 2),
            (true, false) if self.is(2, "index") => self.create_index(session, 3),
            (false, true) if self.is(0, "drop") => self.drop_index(),
            _ => None,
        }
    }

    fn drop_index(&self) -> Option<Vec<Edit>> {
        let at = if self.is(2, "if") { 4 } else { 2 };
        let named = self.words.get(at..)?;
        let single = !named.iter().any(|(_, word)| *word == ",");
        let index = token_name(&texts(named), &[], &["restrict"]);
        let table = self.model.index_tables.get(&index)?;
        let partitioned = self.model.may_be_partitioned(table);
        let cascades = self.is(self.words.len() - 1, "cascade");
        let edit = self.insert_after(1, &self.cased(" CONCURRENTLY"))?;
        (single && !partitioned && !cascades).then(|| vec![edit])
    }

    fn create_index(&self, session: &Session, at: usize) -> Option<Vec<Edit>> {
        let concurrently = self.is(at, "concurrently");
        let at = at + usize::from(concurrently);
        let table = super::create_index(&texts(&self.words))?.table;
        if self.model.may_be_partitioned(&table) {
            return None;
        }
        if !(self.is(at, "if") && self.is(at + 1, "not") && self.is(at + 2, "exists")) {
            return Some(vec![
                self.insert_after(at - 1, &self.cased(" CONCURRENTLY"))?
            ]);
        }
        let (start, _) = self.words.get(at)?;
        let (_, name) = self.words.get(at + 3)?;
        let after = self.words.get(at + 2).map(|(at, word)| at + word.len())?;
        let rest = self.sql.get(after..)?;
        let end = after + rest.len() - rest.trim_start_matches(' ').len();
        let on = usize::from(self.is(at + 5, "only"));
        let rest = texts(self.words.get(at + 5 + on..)?);
        let named = qualify(&table, &fold_token(name));
        let known = self.model.index_tables.contains_key(&named);
        let known = known || self.model.tables.contains(&named);
        if session.lone_query || known || self.model.is_doubted(&table) || !self.is(at + 4, "on") {
            return None;
        }
        let dot = rest.iter().take(4).rposition(|word| *word == ".");
        let schema = rest.get(..dot.map_or(0, |dot| dot + 1))?.concat();
        let drop = self.cased("DROP INDEX CONCURRENTLY IF EXISTS ");
        let written = match concurrently {
            true => String::new(),
            false => self.cased("CONCURRENTLY "),
        };
        Some(vec![
            self.before(&format!("{drop}{schema}{name};"))?,
            (*start..end, written),
        ])
    }

    fn not_valid(&self, session: &Session) -> Option<Vec<Edit>> {
        let Some(Statement::AlterTable(alter)) = self.parsed else {
            return None;
        };
        if session.transaction || session.lone_query {
            return None;
        }
        let partitioned = self.model.may_be_partitioned(&key(&alter.name));
        let every = |actions: &Vec<_>| actions.len() == alter.operations.len();
        let actions = Some(self.actions()).filter(every)?;
        let named = 2 + 2 * usize::from(self.is(2, "if"));
        let named = named + usize::from(self.is(named, "only"));
        let dots = texts(self.words.get(named + 1..)?);
        let dots = dots.chunks(2).take_while(|pair| pair.first() == Some(&"."));
        let table = named + 1 + 2 * dots.count();
        let head = texts(self.words.get(..named)?).join(" ");
        let table = texts(self.words.get(named..table)?).concat();
        let validate = self.cased("VALIDATE CONSTRAINT");
        let (mut edits, mut added) = (Vec::new(), Vec::new());
        for (operation, action) in alter.operations.iter().zip(actions) {
            if !scans(operation, partitioned) {
                continue;
            }
            let is_constraint = |(_, word): &Located| word.eq_ignore_ascii_case("constraint");
            let constraint = action.iter().position(is_constraint)?;
            let (_, name) = action.get(constraint + 1)?;
            let end = action.last().map(|(start, word)| start + word.len())?;
            edits.push((end..end, self.cased(" NOT VALID")));
            added.push(format!("{head} {table} {validate} {name};"));
        }
        let (at, ended) = self.after().filter(|_| !added.is_empty())?;
        if !ended {
            edits.push((self.span.end..self.span.end, ";".to_string()));
        }
        let newline = self.newline();
        let indent = self.indent().unwrap_or_default();
        let added = added.iter().map(|text| format!("{newline}{indent}{text}"));
        edits.push((at..at, added.collect()));
        Some(edits)
    }

    fn lock_timeout(&self, session: &Session) -> Option<Edit> {
        let sets = |max: &&str| lock_timeout_ms(max).is_some_and(|ms| ms > 0.0);
        let max = session.max_timeout.filter(sets)?;
        let set = session.local_timeout.as_ref();
        match set.or(session.lock_timeout.as_ref()) {
            Some(set) => Some((set.span.clone(), format!("'{max}'"))),
            None if session.lone_query && self.refused => None,
            None => {
                let set = self.cased("SET lock_timeout =");
                self.before(&format!("{set} '{max}';"))
            }
        }
    }

    fn truncate(&self) -> Option<Vec<Edit>> {
        let known = |target: &TruncateTableTarget| self.model.tables.contains(&key(&target.name));
        let truncate = match self.parsed {
            Some(Statement::Truncate(all)) if all.table_names.iter().all(known) => all,
            _ => return None,
        };
        let names = truncate.table_names.iter();
        let mut tables: Vec<String> = names.map(|target| key(&target.name)).collect();
        let named = tables.len();
        self.model.cascade(&mut tables);
        if tables.iter().any(|table| self.model.is_doubted(table)) {
            return None;
        }
        let cascade = self.words.len().checked_sub(1)?;
        let identity = 2 * usize::from(self.is(cascade - 1, "identity"));
        let added = tables.iter().skip(named);
        let added: String = added.map(|t| format!(", {}", table_name(t))).collect();
        let (start, word) = self.words.get(cascade)?;
        let kept = self.sql.get(..*start)?.trim_end_matches([' ', '\t']).len();
        Some(vec![
            self.insert_after(cascade - 1 - identity, &added)?,
            (kept..start + word.len(), String::new()),
        ])
    }

    fn is(&self, at: usize, word: &str) -> bool {
        let written = self.words.get(at);
        written.is_some_and(|(_, text)| text.eq_ignore_ascii_case(word))
    }

    fn cased(&self, keywords: &str) -> String {
        let lower = |(_, word): &Located| word.bytes().any(|byte| byte.is_ascii_lowercase());
        match self.words.first().is_some_and(lower) {
            true => keywords.to_lowercase(),
            false => keywords.to_string(),
        }
    }

    fn insert_after(&self, at: usize, text: &str) -> Option<Edit> {
        let (start, word) = self.words.get(at)?;
        let end = start + word.len();
        Some((end..end, text.to_string()))
    }

    fn actions(&self) -> Vec<&[Located<'_>]> {
        let mut depth = 0usize;
        let separates = |(_, word): &Located| {
            match *word {
                "(" | "[" => depth += 1,
                ")" | "]" => depth = depth.saturating_sub(1),
                _ => {}
            }
            depth == 0 && *word == ","
        };
        self.words.split(separates).collect()
    }

    fn indent(&self) -> Option<&str> {
        let lead: usize = self.lead.iter().map(|(_, text)| text.len()).sum();
        let from = self.span.start.checked_sub(lead)?;
        let lead = self.sql.get(from..self.span.start)?;
        let indent = match lead.rfind('\n') {
            Some(at) => lead.get(at + 1..)?,
            None if from == 0 => lead,
            None => return None,
        };
        indent.trim().is_empty().then_some(indent)
    }

    fn before(&self, statement: &str) -> Option<Edit> {
        let indent = self.indent()?;
        let mut line = self.span.start - indent.len();
        let mut at = self.span.start;
        for pair in self.lead.rchunks(2) {
            let &[(_, comment), (_, space)] = pair else {
                break;
            };
            at -= space.len() + comment.len();
            let from = self.sql.get(..at)?.rfind('\n').map_or(0, |n| n + 1);
            let alone = self.sql.get(from..at)?.trim().is_empty();
            let marks = comment.trim_start_matches(['-', ' ']).starts_with('+')
                || comment.starts_with("-- no-transaction");
            if space.matches('\n').count() != 1 || !comment.starts_with("--") || !alone || marks {
                break;
            }
            line = from;
        }
        let newline = self.newline();
        Some((line..line, format!("{indent}{statement}{newline}")))
    }

    fn after(&self) -> Option<(usize, bool)> {
        let rest = self.sql.get(self.span.end..)?;
        let blank = [' ', '\t'];
        let ended = rest.trim_start().strip_prefix(';');
        let tail = ended.unwrap_or(rest).trim_start_matches(blank);
        let comment = match tail.starts_with("--") {
            true => tail.find('\n').unwrap_or(tail.len()),
            false => 0,
        };
        let tail = tail.get(comment..)?;
        let ends = tail.is_empty() || tail.starts_with('\n') || tail.starts_with("\r\n");
        let at = self.sql.len() - tail.len();
        let at = self.sql.get(..at)?.trim_end_matches('\r').len();
        ends.then_some((at, ended.is_some()))
    }

    fn newline(&self) -> &'static str {
        let above = self.lead.iter().any(|(_, text)| text.contains("\r\n"));
        let below = self.after().and_then(|(at, _)| self.sql.get(at..));
        match above || below.is_some_and(|rest| rest.starts_with("\r\n")) {
            true => "\r\n",
            false => "\n",
        }
    }
}

fn texts<'a>(words: &[Located<'a>]) -> Vec<&'a str> {
    words.iter().map(|(_, text)| *text).collect()
}

fn table_name(key: &str) -> String {
    let parts = key.split('.').map(|part| {
        let reserved = RESERVED.split(' ').any(|word| word == part);
        match reserved {
            true => quote(part),
            false => spelled(part, SqlDialect::POSTGRES),
        }
    });
    parts.collect::<Vec<_>>().join(".")
}

fn scans(operation: &AlterTableOperation, partitioned: bool) -> bool {
    let AlterTableOperation::AddConstraint {
        constraint,
        not_valid: false,
    } = operation
    else {
        return false;
    };
    match constraint {
        TableConstraint::Check(check) => check.name.is_some() && check.enforced != Some(false),
        TableConstraint::ForeignKey(key) => {
            let enforced = key.characteristics.as_ref().and_then(|c| c.enforced);
            key.name.is_some() && !partitioned && enforced != Some(false)
        }
        _ => false,
    }
}

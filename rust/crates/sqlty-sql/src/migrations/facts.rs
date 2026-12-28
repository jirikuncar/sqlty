use std::borrow::Cow;
use std::cell::{LazyCell, OnceCell};
use std::iter::repeat;

use sqlparser::ast::{
    AlterColumnOperation, AlterTableOperation, CascadeOption, ColumnOption, DataType, Expr,
    ForValues, Ident, Statement, TableConstraint,
};

use super::locks::{Lazy, Locks, Mode, On};
use super::volatility::{self, Volatility};
use super::{
    create_index, drop_index, is_off, keeps_storage, keeps_value, key, name, rerun_insert,
    token_name, Backfill, Model,
};
use crate::rule_patterns::{
    class, follow, given, listed, scan, scan_statement, Candidate, Conditions, Given, Match, State,
    CONVERTED, EVERY_TABLE, EXISTING, HELD, IN_TRANSACTION, LOCKING, REFERENCED, REFERENCING,
    REFILLED, RUN_BY_TOOL, STORED_DIFFERENTLY, UNBATCHED, UNCLASSIFIED_DEFAULT, UNPARTITIONED,
    UNPROVEN, VOLATILE_DEFAULT,
};

type Unstable = (Volatility, String);

const CONSTRAINTS: [&str; 5] = ["check", "foreign", "primary", "unique", "not"];

pub(super) struct Facts<'s, 'l> {
    pub(super) model: &'s Model,
    pub(super) parsed: Option<&'s Statement>,
    pub(super) words: &'s [&'s str],
    pub(super) locks: &'s Lazy<'l>,
    pub(super) held: &'s Locks,
    pub(super) transaction: bool,
    pub(super) changed: Option<&'s (Backfill, Option<&'s Expr>)>,
    pub(super) remedy: Option<&'static str>,
}

impl Facts<'_, '_> {
    pub(super) fn judge(&self, report: &mut impl FnMut(Match)) {
        self.statement(report);
        self.tables(report);
        self.rows(report);
        self.partition(report);
        if let [alter, table, rest @ ..] = self.words {
            if is(alter, "alter") && is(table, "table") {
                self.actions(rest, report);
            }
        }
    }

    fn statement(&self, report: &mut impl FnMut(Match)) {
        let words = enabled(self.words);
        let state = scan_statement(words.clone());
        let needs = state.needs();
        let have = given(IN_TRANSACTION, self.transaction)
            | known(needs, LOCKING, || self.is_locking())
            | known(needs, EVERY_TABLE, || {
                self.locks.all.iter().any(|lock| lock.on == On::Every)
            })
            | known(needs, UNPARTITIONED, || {
                let mut tables = self.locks.all.iter().filter_map(|lock| lock.on.table());
                !tables.any(|table| self.model.partition_keys.contains_key(table))
            });
        if state.matched(have) {
            let mut candidate = Candidate::new(words.map(Cow::Borrowed).collect(), have);
            let given = |value, text: &mut String| match value {
                Given::Them if self.locks.is_one_table() => text.push_str("it"),
                Given::Them => text.push_str("them"),
                Given::Remedy => self.remedy(text),
                _ => self.locks.write(text),
            };
            candidate.given = &given;
            state.matches(&candidate).for_each(report);
        }
    }

    fn remedy(&self, text: &mut String) {
        match self.remedy {
            Some(remedy) => text.extend([", and ", remedy]),
            None => text.push_str(": run it in a migration without one"),
        }
    }

    fn is_locking(&self) -> bool {
        let mut indexes = drop_index(self.parsed).iter().peekable();
        let created = indexes.peek().is_some() && indexes.all(|index| self.model.is_new(index));
        !created && !self.locks.is_empty()
    }

    fn tables(&self, report: &mut impl FnMut(Match)) {
        const INDEX: [&str; 7] = [
            "create",
            "index",
            "concurrently",
            "if",
            "not",
            "exists",
            "on",
        ];
        let (words, have): (Vec<Cow<str>>, Conditions) = match self.parsed {
            Some(Statement::CreateIndex(index)) if index.concurrently && index.if_not_exists => {
                let new = self.model.is_new(&index.table_name);
                let table = index.table_name.to_string();
                let words = INDEX.into_iter().map(Cow::Borrowed);
                (words.chain([table.into()]).collect(), given(EXISTING, !new))
            }
            None => match create_index(self.words) {
                Some(index) if index.concurrently && index.if_not_exists => {
                    let new = self.model.created.contains(&index.table);
                    let words = INDEX.into_iter().map(Cow::Borrowed);
                    let words = words.chain([index.table.into()]);
                    (words.collect(), given(EXISTING, !new))
                }
                _ => return,
            },
            Some(Statement::Truncate(truncate))
                if truncate.cascade == Some(CascadeOption::Cascade) =>
            {
                let names = truncate.table_names.iter().map(|target| &target.name);
                let created = names.clone().all(|name| self.model.is_new(name));
                let referenced = names.clone().any(|name| self.model.may_be_referenced(name));
                let tables = listed(&names.collect::<Vec<_>>(), "`, `");
                (
                    vec!["truncate".into(), tables.into(), "cascade".into()],
                    given(REFERENCED, !created && referenced),
                )
            }
            _ => return,
        };
        let state = scan_statement(words.iter().map(|word| &**word));
        state.matches(&Candidate::new(words, have)).for_each(report);
    }

    fn rows(&self, report: &mut impl FnMut(Match)) {
        let refilled = self.parsed.and_then(rerun_insert);
        let refilled = refilled.filter(|table| !self.model.created.contains(table));
        let (known, table, have): (&[&str], &str, Conditions) = match (self.changed, &refilled) {
            (Some((target, selection)), _) => {
                let batched = selection.is_some_and(|expr| self.model.batched(target, expr));
                (target.words, &target.table, given(UNBATCHED, !batched))
            }
            (None, Some(table)) => (&["insert", "into"], table, REFILLED),
            (None, None) => return,
        };
        let words = known.iter().copied().chain([table]);
        let state = scan_statement(words.clone());
        if state.matched(have) {
            let words = words.map(Cow::Borrowed).collect();
            let candidate = Candidate::new(words, have);
            state.matches(&candidate).for_each(report);
        }
    }

    fn partition(&self, report: &mut impl FnMut(Match)) {
        let Some(Statement::CreateTable(create)) = self.parsed else {
            return;
        };
        if let (Some(parent), Some(bounds)) = (&create.partition_of, &create.for_values) {
            if *bounds != ForValues::Default {
                self.scanned_default(&key(parent), report);
            }
        }
    }

    fn scanned_default(&self, parent: &str, report: &mut impl FnMut(Match)) {
        const PARTITION: [usize; 5] = [class("partition"), class("of"), 0, class("default"), 0];
        let Some(default) = self.model.unproven_default(parent) else {
            return;
        };
        let words = ["partition", "of", parent, "default", default].map(Cow::Borrowed);
        let mut candidate = Candidate::new(words.to_vec(), UNPROVEN);
        let given = |_, text: &mut String| self.locks.write_about(&[default], text);
        candidate.given = &given;
        follow(PARTITION).matches(&candidate).for_each(report);
    }

    fn actions(&self, rest: &[&str], report: &mut impl FnMut(Match)) {
        const ALTER: [usize; 3] = [class("alter"), class("table"), 0];
        let rest = after(after(rest, &["if", "exists"]), &["only"]);
        let Some((written, rest)) = rest.split_at_checked(name_width(rest)) else {
            return;
        };
        let rest = after(rest, &["*"]);
        let operations = match self.parsed {
            Some(Statement::AlterTable(alter)) => alter.operations.as_slice(),
            _ => &[],
        };
        let aligned = operations.len() == split(rest).count();
        let operations = operations.iter().filter(|_| aligned).map(Some);
        let table = OnceCell::new();
        let start = follow(ALTER);
        for (words, operation) in split(rest).zip(operations.chain(repeat(None))) {
            let action = Action {
                facts: self,
                written,
                table: &table,
                words,
                operation,
            };
            action.judge(start, report);
        }
    }
}

struct Action<'a, 's, 'l> {
    facts: &'a Facts<'s, 'l>,
    written: &'a [&'a str],
    table: &'a OnceCell<String>,
    words: &'a [&'a str],
    operation: Option<&'a AlterTableOperation>,
}

impl Action<'_, '_, '_> {
    fn table(&self) -> &str {
        self.table
            .get_or_init(|| token_name(self.written, &[], &[]))
    }

    fn judge(&self, start: &'static State, report: &mut impl FnMut(Match)) {
        let words = canonical(self.words);
        let words = words.iter().copied().flatten().copied();
        let words = words.filter(outermost());
        let state = scan(start, words.clone());
        let needs = state.needs();
        let unstable = LazyCell::new(|| self.unstable_default());
        let have = self.have(needs, &unstable);
        if state.matched(have) {
            let named = ["alter", "table", self.table()].map(Cow::Borrowed);
            let words = named.into_iter().chain(words.map(Cow::Borrowed));
            let mut candidate = Candidate::new(words.collect(), have);
            let given = |value, text: &mut String| match value {
                Given::Call => text.extend(unstable.iter().map(|(_, call)| call.as_str())),
                value => self.write(value, text),
            };
            candidate.given = &given;
            state.matches(&candidate).for_each(&mut *report);
        }
        if let Some(AlterTableOperation::AttachPartitionOf { for_values, .. }) = self.operation {
            if *for_values != ForValues::Default && !self.is_new() {
                self.facts.scanned_default(self.table(), report);
            }
        }
    }

    fn is_new(&self) -> bool {
        self.facts.model.created.contains(self.table())
    }

    fn have(
        &self,
        needs: Conditions,
        unstable: &LazyCell<Option<Unstable>, impl FnOnce() -> Option<Unstable>>,
    ) -> Conditions {
        let have = given(IN_TRANSACTION, self.facts.transaction)
            | given(RUN_BY_TOOL, self.facts.remedy.is_some())
            | known(needs, HELD, || self.facts.held.holds(self.table()));
        if needs & !(IN_TRANSACTION | RUN_BY_TOOL | HELD) == 0 || self.is_new() {
            return have;
        }
        let model = self.facts.model;
        let volatility = |wanted| matches!(&**unstable, Some((found, _)) if *found == wanted);
        have | LOCKING
            | known(needs, REFERENCING, || model.may_reference(self.table()))
            | known(needs, UNPROVEN, || self.is_unproven())
            | known(needs, VOLATILE_DEFAULT, || volatility(Volatility::Volatile))
            | known(needs, UNCLASSIFIED_DEFAULT, || {
                volatility(Volatility::Unclassified)
            })
            | match needs & (CONVERTED | STORED_DIFFERENTLY) {
                0 => 0,
                _ => self.rewritten_type(),
            }
    }

    fn unstable_default(&self) -> Option<Unstable> {
        let Some(AlterTableOperation::AddColumn { column_def, .. }) = self.operation else {
            return None;
        };
        let mut options = column_def.options.iter().rev();
        let default = options.find_map(|option| match &option.option {
            ColumnOption::Default(expr) => Some(expr),
            _ => None,
        });
        volatility::unstable_call(default?, &self.facts.model.functions)
    }

    fn is_unproven(&self) -> bool {
        let model = self.facts.model;
        match self.operation {
            Some(AlterTableOperation::AlterColumn { column_name, .. }) => {
                !model.proves_not_null(self.table(), &name(column_name))
            }
            Some(AlterTableOperation::AttachPartitionOf { partition, .. }) => {
                let partition = key(partition);
                !model.created.contains(&partition)
                    && !model.proves_bounds(&partition, self.table())
            }
            _ => false,
        }
    }

    fn retyped(&self) -> Option<(&Ident, &DataType, Option<&Expr>)> {
        match self.operation {
            Some(AlterTableOperation::AlterColumn {
                column_name,
                op:
                    AlterColumnOperation::SetDataType {
                        data_type, using, ..
                    },
            }) => Some((column_name, data_type, using.as_ref())),
            _ => None,
        }
    }

    fn stored_type(&self, column: &Ident) -> Option<&DataType> {
        let model = self.facts.model;
        let recorded = || model.types.get(self.table())?.get(&name(column));
        let recalled = match self.facts.parsed {
            Some(Statement::AlterTable(alter)) => model.history.as_ref().zip(Some(&alter.name)),
            _ => None,
        };
        recalled
            .and_then(|(history, table)| history.column_type(table, column))
            .or_else(recorded)
    }

    fn rewritten_type(&self) -> Conditions {
        let Some((column, data_type, using)) = self.retyped() else {
            return 0;
        };
        let old = self.stored_type(column);
        let column = name(column);
        let typed = old.is_some_and(|old| keeps_storage(old, data_type));
        let converted = using.is_some_and(|using| {
            let kept = old.and_then(|old| keeps_value(using, &column, old));
            !kept.is_some_and(|ty| keeps_storage(ty, data_type))
        });
        match (typed, using) {
            (true, _) => given(CONVERTED, converted),
            (false, Some(_)) => given(STORED_DIFFERENTLY, converted),
            (false, None) => STORED_DIFFERENTLY,
        }
    }

    fn write(&self, value: Given, text: &mut String) {
        match value {
            Given::Held => self.held(text),
            Given::Remedy => self.facts.remedy(text),
            Given::Type => text.extend(self.retyped().map(|(_, ty, _)| ty.to_string())),
            Given::Using => {
                let using = self.retyped().and_then(|(.., using)| using);
                text.extend(using.map(Expr::to_string));
            }
            _ => self.lock(text),
        }
    }

    fn held(&self, text: &mut String) {
        let table = self.table();
        let constraint = match self.operation {
            Some(AlterTableOperation::ValidateConstraint { name }) => super::name(name),
            _ => String::new(),
        };
        let referenced = self.facts.model.referenced_by(table, &constraint);
        let tables = [table, referenced.unwrap_or(table)];
        self.facts.held.write_about(&tables, text);
    }

    fn lock(&self, text: &mut String) {
        if self.operation.is_none() {
            let mode = match self.words.iter().any(|word| is(word, "foreign")) {
                true => Mode::ShareRowExclusive,
                false => Mode::AccessExclusive,
            };
            let mut locks = Locks::default();
            locks.take(On::Table(self.table().to_string()), mode);
            return locks.write(text);
        }
        let other = match self.operation {
            Some(
                AlterTableOperation::AttachPartitionOf { partition, .. }
                | AlterTableOperation::DetachPartitionOf { partition, .. },
            ) => Some(partition),
            Some(AlterTableOperation::AddConstraint {
                constraint: TableConstraint::ForeignKey(fk),
                ..
            }) => Some(&fk.foreign_table),
            _ => None,
        };
        let other = other.map(key);
        let table = self.table();
        let tables = [table, other.as_deref().unwrap_or(table)];
        self.facts.locks.write_about(&tables, text);
    }
}

fn known(needs: Conditions, fact: Conditions, holds: impl FnOnce() -> bool) -> Conditions {
    given(fact, needs & fact != 0 && holds())
}

fn is(word: &str, known: &str) -> bool {
    word.eq_ignore_ascii_case(known)
}

fn starts(words: &[&str], known: &[&str]) -> bool {
    words.len() >= known.len() && words.iter().zip(known).all(|(word, known)| is(word, known))
}

fn after<'w, 's>(words: &'w [&'s str], known: &[&str]) -> &'w [&'s str] {
    let skipped = if starts(words, known) { known.len() } else { 0 };
    words.get(skipped..).unwrap_or_default()
}

fn name_width(words: &[&str]) -> usize {
    let dots = words.iter().skip(1).step_by(2);
    1 + 2 * dots.take_while(|word| **word == ".").count()
}

fn enabled<'w>(words: &'w [&'w str]) -> impl Iterator<Item = &'w str> + Clone {
    let optional = words
        .first()
        .is_some_and(|head| is(head, "reindex") || is(head, "repack"));
    let options = match optional && starts(words.get(1..).unwrap_or_default(), &["("]) {
        true => words.iter().position(|word| *word == ")").unwrap_or(0),
        false => 0,
    };
    let values = words.iter().skip(1).map(Some).chain([None]);
    let on = move |(at, (_, value)): &(usize, (_, Option<&&str>))| {
        *at >= options || !value.is_some_and(|value| is_off(value))
    };
    let mut qualified = qualified();
    let enabled = words.iter().zip(values).enumerate().filter(on);
    let enabled = enabled.map(|(_, (word, _))| *word);
    enabled.filter(move |word| !(optional && qualified(word)))
}

fn depth(word: &str) -> i32 {
    match word {
        "(" | "[" => 1,
        ")" | "]" => -1,
        _ => 0,
    }
}

fn split<'w, 's>(words: &'w [&'s str]) -> impl Iterator<Item = &'w [&'s str]> {
    let mut open = 0;
    words.split(move |word| {
        open += depth(word);
        open == 0 && *word == ","
    })
}

fn qualified() -> impl FnMut(&str) -> bool + Clone {
    let mut dot = false;
    move |word| {
        let named = std::mem::replace(&mut dot, word == ".");
        named || dot
    }
}

fn outermost() -> impl FnMut(&&str) -> bool + Clone {
    let (mut open, mut changes, mut sets) = (0, false, false);
    let mut qualified = qualified();
    move |word| {
        let change = depth(word);
        open += change;
        let default = sets && is(word, "default");
        sets = changes && is(word, "set");
        changes = is(word, "delete") || is(word, "update");
        !qualified(word) && open == 0 && change == 0 && !default
    }
}

fn canonical<'w>(words: &'w [&'w str]) -> [&'w [&'w str]; 4] {
    let (verb, rest) = words.split_at_checked(1).unwrap_or_default();
    let named = |rest: &'w [&'w str], skipped: &[&str]| {
        let (column, rest) = rest.split_at_checked(1).unwrap_or_default();
        [verb, &["column"], column, after(rest, skipped)]
    };
    if starts(verb, &["alter"]) && !starts(rest, &["constraint"]) {
        return named(after(rest, &["column"]), &["set", "data"]);
    }
    if !starts(verb, &["add"]) {
        return [verb, rest, &[], &[]];
    }
    let skipped = if starts(rest, &["constraint"]) { 2 } else { 0 };
    let rest = rest.get(skipped..).unwrap_or_default();
    let constraint = |word: &&str| CONSTRAINTS.iter().any(|known| is(word, known));
    let excludes = starts(rest, &["exclude", "("]) || starts(rest, &["exclude", "using"]);
    match excludes || rest.first().is_some_and(constraint) {
        true => [verb, rest, &[], &[]],
        false => {
            let rest = after(rest, &["column"]);
            named(after(rest, &["if", "not", "exists"]), &[])
        }
    }
}

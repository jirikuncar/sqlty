use sqlparser::ast::{AlterTable, AlterTableOperation, CreateTable, Statement, TableConstraint};

use super::{create_index, is_one_of, key, renamed_table, token_name, Model};

const FOLLOWED: [&str; 22] = [
    "abort",
    "analyze",
    "begin",
    "comment",
    "commit",
    "copy",
    "delete",
    "drop",
    "end",
    "grant",
    "insert",
    "lock",
    "refresh",
    "reindex",
    "release",
    "revoke",
    "rollback",
    "savepoint",
    "start",
    "truncate",
    "update",
    "vacuum",
];

const CREATED: [&str; 19] = [
    "aggregate",
    "domain",
    "extension",
    "function",
    "global",
    "index",
    "local",
    "materialized",
    "or",
    "policy",
    "publication",
    "role",
    "schema",
    "sequence",
    "table",
    "temp",
    "temporary",
    "trigger",
    "type",
];

const ALSO_CREATED: [&str; 5] = ["unique", "unlogged", "user", "view", "statistics"];

const ALTERED: [&str; 11] = [
    "default",
    "function",
    "index",
    "materialized",
    "policy",
    "publication",
    "role",
    "sequence",
    "table",
    "type",
    "view",
];

pub(super) fn follows(words: &[&str]) -> bool {
    let (verb, kind) = (words.first(), words.get(1));
    let has = |known: &[&str]| words.iter().any(|word| is_one_of(Some(word), known));
    match verb.map(|verb| verb.to_ascii_lowercase()).as_deref() {
        Some("create") if is_one_of(kind, &["schema"]) => !words
            .iter()
            .skip(2)
            .any(|word| is_one_of(Some(word), &["create"])),
        Some("create") => is_one_of(kind, &CREATED) || is_one_of(kind, &ALSO_CREATED),
        Some("alter") => is_one_of(kind, &ALTERED),
        Some("set" | "reset") => !has(&["search_path", "schema"]),
        _ => is_one_of(verb, &FOLLOWED),
    }
}

impl Model {
    pub(super) fn is_doubted(&self, table: &str) -> bool {
        self.unsure || self.doubted.contains(table)
    }

    pub(super) fn may_be_partitioned(&self, table: &str) -> bool {
        self.partition_keys.contains_key(table) || self.unsure && !self.tables.contains(table)
    }

    pub(super) fn doubt(&mut self, words: &[&str], parsed: Option<&Statement>, copied: bool) {
        match parsed {
            Some(Statement::CreateTable(create)) => self.doubt_created(create, copied),
            Some(Statement::AlterTable(alter)) => self.doubt_altered(alter),
            Some(_) => {}
            None => self.doubt_unread(words),
        }
        if let Some(index) = create_index(words).filter(|index| index.name.is_none()) {
            self.doubted.insert(index.table);
        }
    }

    fn doubt_created(&mut self, create: &CreateTable, copied: bool) {
        let hidden = create.partition_of.is_some() || create.partition_by.is_some();
        if copied || hidden || create.constraints.iter().any(hides_index) {
            self.doubted.insert(key(&create.name));
        }
    }

    fn doubt_altered(&mut self, alter: &AlterTable) {
        let table = key(&alter.name);
        for operation in &alter.operations {
            match operation {
                AlterTableOperation::AddConstraint { constraint, .. }
                    if hides_index(constraint) =>
                {
                    self.doubted.insert(table.clone());
                }
                AlterTableOperation::AttachPartitionOf { partition, .. } => {
                    self.doubted.insert(key(partition));
                }
                AlterTableOperation::RenameTable { table_name } => {
                    self.unsure |= self.index_tables.contains_key(&table);
                    self.moved(&table, renamed_table(&table, table_name));
                }
                _ => {}
            }
        }
    }

    fn doubt_unread(&mut self, words: &[&str]) {
        let is = |at: usize, known: &str| {
            let word = words.get(at);
            word.is_some_and(|word| word.eq_ignore_ascii_case(known))
        };
        let table = words
            .iter()
            .take(4)
            .any(|word| is_one_of(Some(word), &["table"]));
        self.unsure |= is(0, "create") && table || is(0, "alter") && is(1, "index");
        if !(is(0, "alter") && is(1, "table")) {
            return;
        }
        let at = if is(2, "if") { 4 } else { 2 };
        let at = at + usize::from(is(at, "only"));
        let written = words.get(at..).unwrap_or_default();
        let dots = written.iter().skip(1).step_by(2);
        let dots = dots.take_while(|word| **word == ".").count();
        let table = token_name(written.get(..=2 * dots).unwrap_or_default(), &[], &[]);
        if let [.., set, schema, to] = words {
            if set.eq_ignore_ascii_case("set") && schema.eq_ignore_ascii_case("schema") {
                let short = table.rsplit('.').next().unwrap_or(&table);
                let moved = token_name(&[to, ".", short], &[], &[]);
                self.doubted.insert(moved.clone());
                self.moved(&table, moved);
            }
        }
        self.doubted.insert(table);
    }

    fn moved(&mut self, from: &str, to: String) {
        if let Some(keys) = self.partition_keys.get(from).cloned() {
            self.partition_keys.insert(to.clone(), keys);
        }
        if self.doubted.contains(from) {
            self.doubted.insert(to);
        }
    }
}

fn hides_index(constraint: &TableConstraint) -> bool {
    matches!(
        constraint,
        TableConstraint::Exclude(_)
            | TableConstraint::PrimaryKeyUsingIndex(_)
            | TableConstraint::UniqueUsingIndex(_)
    )
}

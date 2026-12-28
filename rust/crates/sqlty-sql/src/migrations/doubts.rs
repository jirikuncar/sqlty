use sqlparser::ast::{
    AlterTable, AlterTableOperation, CreateTable, DropBehavior, ObjectName, Statement,
};

use super::{create_index, key, name, renamed_table, token_name, Model};

impl Model {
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
        let table = key(&create.name);
        let parents = create.inherits.iter().flatten().chain(&create.partition_of);
        self.doubted.extend(parents.clone().map(key));
        let again = !create.if_not_exists && self.tables.contains(&table);
        if again
            || copied
            || parents.count() > 0
            || create.partition_by.is_some()
            || is_dotted(&create.name)
        {
            self.doubted.insert(table);
        }
    }

    fn doubt_altered(&mut self, alter: &AlterTable) {
        let table = key(&alter.name);
        for operation in &alter.operations {
            if self.hides(&table, operation) || is_dotted(&alter.name) {
                self.doubted.insert(table.clone());
            }
            match operation {
                AlterTableOperation::AttachPartitionOf { partition, .. } => {
                    self.doubted.insert(key(partition));
                }
                AlterTableOperation::Inherit { parent } => {
                    self.doubted.insert(key(parent));
                }
                AlterTableOperation::RenameTable { table_name } => {
                    self.moved(&table, renamed_table(&table, table_name));
                }
                _ => {}
            }
        }
    }

    fn hides(&self, table: &str, operation: &AlterTableOperation) -> bool {
        const CASCADE: Option<DropBehavior> = Some(DropBehavior::Cascade);
        match operation {
            AlterTableOperation::DropConstraint {
                name: dropped,
                drop_behavior,
                ..
            } => {
                let dropped = name(dropped);
                let keys = self.foreign_keys.get(table);
                let keys = keys.filter(|keys| !keys.is_empty());
                *drop_behavior == CASCADE
                    || keys.is_some_and(|keys| keys.iter().all(|key| key.name != dropped))
            }
            AlterTableOperation::DropColumn { drop_behavior, .. } => *drop_behavior == CASCADE,
            AlterTableOperation::RenameColumn { .. }
            | AlterTableOperation::RenameConstraint { .. }
            | AlterTableOperation::Inherit { .. }
            | AlterTableOperation::NoInherit { .. }
            | AlterTableOperation::AttachPartitionOf { .. }
            | AlterTableOperation::DetachPartitionOf { .. } => true,
            _ => false,
        }
    }

    fn doubt_unread(&mut self, words: &[&str]) {
        let is = |at: usize, known: &str| {
            let word = words.get(at);
            word.is_some_and(|word| word.eq_ignore_ascii_case(known))
        };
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

fn is_dotted(table: &ObjectName) -> bool {
    let mut parts = table.0.iter().filter_map(|part| part.as_ident());
    parts.any(|part| part.value.contains('.'))
}

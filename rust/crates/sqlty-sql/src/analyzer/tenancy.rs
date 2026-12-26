use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::ops::ControlFlow;
use std::rc::Rc;

use sqlparser::ast::{
    visit_expressions, Assignment, AssignmentTarget, BinaryOperator, Distinct, Expr, GroupByExpr,
    Ident, InTarget, Insert, JoinConstraint, JoinOperator, Merge, MergeAction, MergeClauseKind,
    MergeInsertExpr, MergeInsertKind, MergeUpdateExpr, MergeUpdateKind, ObjectName,
    OnConflictAction, OnInsert, Query, Select, SelectItem, SelectItemQualifiedWildcardKind,
    SetExpr, Spanned, Statement, TableFactor, TableObject, TableWithJoins, Value,
    WildcardAdditionalOptions,
};

use super::ast::{conjuncts, strip};
use super::context::{Analyzer, Branch, Carried, Hidden, TenantSink, Unpinned};
use super::grouping::has_aggregate;
use super::names::{object_name, table_key};
use super::sources::{any_merging_join, relation_name, Scope};
use super::writes::{assigned_values, written_rows};
use crate::column::Column;
use crate::diagnostics::{Diagnostics, Rule};

type Node = (String, String);

#[derive(Default)]
struct Pins {
    pinned: Vec<Node>,
    arcs: HashMap<Node, Vec<Node>>,
}

impl Carried {
    pub(crate) fn hiding(mut self, hidden: impl Iterator<Item = (String, String)>) -> Self {
        self.unpinned.extend(hidden.map(|(table, key)| Unpinned {
            message: String::new(),
            table,
            key,
            span: sqlparser::tokenizer::Span::empty(),
            alternatives: Vec::new(),
        }));
        self
    }

    pub(super) fn returned_by(&mut self, returns: impl Fn(&str) -> bool) -> Hidden {
        let mut hidden = Hidden::new();
        self.unpinned.retain_mut(|found| {
            for options in found.alternatives.iter_mut().flatten() {
                options.retain(|(_, column)| returns(column));
            }
            (found.alternatives).retain(|key| key.iter().all(|options| !options.is_empty()));
            if found.alternatives.is_empty() {
                hidden.insert((found.table.clone(), found.key.clone()));
            }
            !found.alternatives.is_empty()
        });
        hidden
    }
}

impl<N> Unpinned<N> {
    fn with<M>(self, alternatives: Vec<Vec<Vec<M>>>) -> Unpinned<M> {
        Unpinned {
            message: self.message,
            table: self.table,
            key: self.key,
            span: self.span,
            alternatives,
        }
    }

    fn map<M>(mut self, f: impl Fn(N) -> M) -> Unpinned<M> {
        let alternatives = std::mem::take(&mut self.alternatives)
            .into_iter()
            .map(|key| {
                key.into_iter()
                    .map(|options| options.into_iter().map(&f).collect())
                    .collect()
            })
            .collect();
        self.with(alternatives)
    }

    fn reported(self) -> Unpinned<Node> {
        self.map(|_| (String::new(), String::new()))
    }
}

#[derive(Clone, Copy)]
enum Holds<'a> {
    All,
    Only(&'a [String]),
    Except(&'a [String]),
}

impl Holds<'_> {
    fn covers(&self, reference: &str) -> bool {
        match self {
            Holds::All => true,
            Holds::Only(sources) => sources.iter().any(|source| source == reference),
            Holds::Except(sources) => !sources.iter().any(|source| source == reference),
        }
    }
}

impl Analyzer<'_> {
    pub(super) fn check_tenant_select(&self, select: &Select, scope: &Scope) {
        if !self.judges_tenancy() {
            return;
        }
        let mut pins = Pins::default();
        self.pin_carried(scope, &mut pins);
        for table in &select.from {
            self.read_joins(table, scope, &mut pins);
        }
        for term in select.selection.iter().flat_map(conjuncts) {
            self.read_term(term, scope, Holds::All, &mut pins);
        }
        let factors = select.from.iter().flat_map(factors);
        let unpinned = self.unpinned(factors, scope, &pins, |_| "read");
        match &self.tenant_sink {
            Some(sink) if sink.at.contains_key(&(select as *const Select)) => {
                let branch = self.carry(select, scope, &pins, unpinned);
                sink.found.borrow_mut()[sink.at[&(select as *const Select)]] = Some(branch);
            }
            _ => self.report(unpinned),
        }
    }

    pub(super) fn tenant_sink(&self, query: &Query) -> Option<Rc<TenantSink>> {
        let mut selects = Vec::new();
        (self.judges_tenancy() && body_selects(query, &mut selects)).then(|| {
            Rc::new(TenantSink {
                at: selects
                    .iter()
                    .enumerate()
                    .map(|(at, &select)| (select, at))
                    .collect(),
                found: RefCell::new(selects.iter().map(|_| None).collect()),
            })
        })
    }

    pub(super) fn carried(&self, columns: &[Column]) -> Option<Carried> {
        let sink = self.tenant_sink.as_ref()?;
        let found = std::mem::take(&mut *sink.found.borrow_mut());
        let names: Vec<String> = columns.iter().map(|c| self.column_key(&c.name)).collect();
        let unique = names.iter().collect::<HashSet<_>>().len() == names.len();
        let whole = unique
            && (found.iter())
                .all(|branch| branch.as_ref().is_some_and(|b| b.width == columns.len()));
        if !whole {
            for branch in found.into_iter().flatten() {
                self.report(
                    branch
                        .unpinned
                        .into_iter()
                        .map(Unpinned::reported)
                        .collect(),
                );
            }
            return None;
        }
        let name = |at: usize| names[at].clone();
        let mut branches = found.into_iter().flatten();
        let first = branches.next()?;
        let mut pinned = first.pinned.clone();
        let mut unpinned = first.unpinned;
        for branch in branches {
            pinned.retain(|at| branch.pinned.contains(at));
            unpinned.extend(branch.unpinned);
        }
        let mut met = HashSet::new();
        unpinned.retain(|found| met.insert((found.message.clone(), found.alternatives.clone())));
        Some(Carried {
            pinned: pinned.into_iter().map(name).collect(),
            unpinned: (unpinned.into_iter())
                .map(|found| found.map(|at| (String::new(), name(at))))
                .collect(),
        })
    }

    fn carry(
        &self,
        select: &Select,
        scope: &Scope,
        pins: &Pins,
        unpinned: Vec<Unpinned<Node>>,
    ) -> Branch {
        let passed = self.passed(select, scope);
        let width = passed.as_ref().map_or(usize::MAX, Vec::len);
        let passed = passed.unwrap_or_default();
        let reached = pins.reached();
        let pinned = (0..passed.len())
            .filter(|&at| {
                passed[at]
                    .as_ref()
                    .is_some_and(|node| reached.contains(node))
            })
            .collect();
        let feeders = pins.feeders();
        let reached_nodes = &reached;
        let mut carried = Vec::new();
        let mut lost = Vec::new();
        for found in unpinned {
            let alternatives: Vec<Vec<Vec<usize>>> = (found.alternatives.iter())
                .map(|key| {
                    key.iter()
                        .filter(|options| !options.iter().any(|n| reached_nodes.contains(n)))
                        .map(|options| {
                            let sources = feeders.reaching(options);
                            (0..passed.len())
                                .filter(|&at| {
                                    passed[at].as_ref().is_some_and(|n| sources.contains(n))
                                })
                                .collect()
                        })
                        .collect()
                })
                .filter(|key: &Vec<Vec<usize>>| key.iter().all(|options| !options.is_empty()))
                .collect();
            match alternatives.is_empty() {
                true => lost.push(found),
                false => carried.push(found.with(alternatives)),
            }
        }
        self.report(lost);
        Branch {
            width,
            pinned,
            unpinned: carried,
        }
    }

    fn passed(&self, select: &Select, scope: &Scope) -> Option<Vec<Option<Node>>> {
        if matches!(select.distinct, Some(Distinct::On(_))) || select.qualify.is_some() {
            return None;
        }
        let keys: Vec<Node> = match &select.group_by {
            GroupByExpr::Expressions(keys, _) => keys,
            GroupByExpr::All(_) => return None,
        }
        .iter()
        .filter_map(|key| self.local_node(key, scope))
        .collect();
        let grouped = select.having.is_some()
            || !matches!(&select.group_by, GroupByExpr::Expressions(keys, _) if keys.is_empty())
            || select.projection.iter().any(|item| {
                matches!(item, SelectItem::UnnamedExpr(expr) | SelectItem::ExprWithAlias { expr, .. }
                    if has_aggregate(expr))
            });
        let mut passed = Vec::new();
        for item in &select.projection {
            let (reference, options) = match item {
                SelectItem::UnnamedExpr(expr)
                | SelectItem::ExprWithAlias { expr, .. }
                | SelectItem::ExprWithAliases { expr, .. }
                    if !has_window(expr) =>
                {
                    let node = self.local_node(expr, scope);
                    passed.push(node.filter(|node| !grouped || keys.contains(node)));
                    continue;
                }
                SelectItem::Wildcard(options) => (None, options),
                SelectItem::QualifiedWildcard(
                    SelectItemQualifiedWildcardKind::ObjectName(name),
                    options,
                ) => (Some(object_name(name)), options),
                _ => return None,
            };
            if *options != WildcardAdditionalOptions::default()
                || reference.is_none() && any_merging_join(&select.from)
            {
                return None;
            }
            for source in scope.star_sources(reference.as_deref()) {
                let table = source.table.named()?;
                let names: Vec<String> = match self.virtual_columns(table) {
                    Some(columns) if columns.iter().any(Column::is_unknown_star) => return None,
                    Some(columns) => columns
                        .iter()
                        .map(|column| self.column_key(&column.name))
                        .collect(),
                    None => (self.schema.table(table)?.iter())
                        .filter(|column| !column.invisible)
                        .map(|column| column.name.clone())
                        .collect(),
                };
                for name in names {
                    passed.push((!grouped).then(|| (source.reference.clone(), name)));
                }
            }
        }
        Some(passed)
    }

    fn local_node(&self, expr: &Expr, scope: &Scope) -> Option<Node> {
        let (node, _) = self.tenant_node(expr, scope)?;
        scope.reads(&node.0).then_some(node)
    }

    fn pin_carried(&self, scope: &Scope, pins: &mut Pins) {
        for source in scope {
            let carried = source
                .table
                .named()
                .and_then(|table| self.carried_by(table));
            for column in carried.iter().flat_map(|carried| &carried.pinned) {
                pins.pinned.push((source.reference.clone(), column.clone()));
            }
        }
    }

    fn report(&self, unpinned: Vec<Unpinned<Node>>) {
        if let Some(view) = &self.view {
            let hidden = unpinned.into_iter().map(|found| (found.table, found.key));
            view.hidden.borrow_mut().extend(hidden);
            return;
        }
        for found in unpinned {
            let _at = self.diag.at(found.span);
            self.diag.record(Rule::TenantScope, found.message);
        }
    }

    pub(super) fn check_tenant_dml(&self, stmt: &Statement) {
        if !self.judges_tenancy() {
            return;
        }
        let (target, joined, selection, verb): (_, Vec<&TableWithJoins>, _, _) = match stmt {
            Statement::Insert(
                insert @ Insert {
                    table: TableObject::TableName(name),
                    ..
                },
            ) => return self.check_tenant_insert(insert, name),
            Statement::Update(update) => {
                self.check_tenant_update(update);
                let from = update.from.iter().flat_map(|from| match from {
                    sqlparser::ast::UpdateTableFromKind::BeforeSet(tables)
                    | sqlparser::ast::UpdateTableFromKind::AfterSet(tables) => tables,
                });
                let joined = std::iter::once(&update.table).chain(from).collect();
                (
                    Some(&update.table.relation),
                    joined,
                    update.selection.as_ref(),
                    "updated",
                )
            }
            Statement::Delete(delete) => {
                let (sqlparser::ast::FromTable::WithFromKeyword(tables)
                | sqlparser::ast::FromTable::WithoutKeyword(tables)) = &delete.from;
                let joined = tables.iter().chain(delete.using.iter().flatten()).collect();
                (
                    tables.first().map(|table| &table.relation),
                    joined,
                    delete.selection.as_ref(),
                    "deleted from",
                )
            }
            Statement::Merge(merge) => return self.check_tenant_merge(merge),
            _ => return,
        };
        let tables: Vec<TableWithJoins> = joined.into_iter().cloned().collect();
        let mut quiet = self.clone();
        quiet.diag = Diagnostics::collecting();
        let Ok((analyzer, scope)) = quiet.scope_of(&tables);
        let mut pins = Pins::default();
        analyzer.pin_carried(&scope, &mut pins);
        for table in &tables {
            analyzer.read_joins(table, &scope, &mut pins);
        }
        for term in selection.into_iter().flat_map(conjuncts) {
            analyzer.read_term(term, &scope, Holds::All, &mut pins);
        }
        let target = target.and_then(relation_name);
        let factors = tables.iter().flat_map(factors);
        let unpinned = analyzer.unpinned(factors, &scope, &pins, |reference| {
            match Some(reference) == target.as_deref() {
                true => verb,
                false => "read",
            }
        });
        self.report(unpinned);
    }

    fn check_tenant_merge(&self, merge: &Merge) {
        let relation = |relation: &TableFactor| TableWithJoins {
            relation: relation.clone(),
            joins: Vec::new(),
        };
        let tables = [relation(&merge.table), relation(&merge.source)];
        let mut quiet = self.clone();
        quiet.diag = Diagnostics::collecting();
        let Ok((analyzer, scope)) = quiet.scope_of(&tables);
        let acts = |kind: MergeClauseKind| {
            (merge.clauses.iter()).any(|clause| {
                clause.clause_kind == kind
                    && !matches!(clause.action, MergeAction::DoNothing { .. })
            })
        };
        let inserts =
            acts(MergeClauseKind::NotMatched) || acts(MergeClauseKind::NotMatchedByTarget);
        let target = relation_name(&merge.table).into_iter().collect::<Vec<_>>();
        let holds = match (inserts, acts(MergeClauseKind::NotMatchedBySource)) {
            (false, false) => Holds::All,
            (true, false) => Holds::Only(&target),
            (false, true) => Holds::Except(&target),
            (true, true) => Holds::Only(&[]),
        };
        let mut pins = Pins::default();
        analyzer.pin_carried(&scope, &mut pins);
        for table in &tables {
            analyzer.read_joins(table, &scope, &mut pins);
        }
        for term in conjuncts(&merge.on) {
            analyzer.read_term(term, &scope, holds, &mut pins);
        }
        let factors = tables.iter().flat_map(factors);
        let target = target.first();
        self.report(analyzer.unpinned(factors, &scope, &pins, |reference| {
            match Some(reference) == target.map(String::as_str) {
                true => "merged into",
                false => "read",
            }
        }));
        let TableFactor::Table { name, .. } = &merge.table else {
            return;
        };
        let Some(tenant_columns) = self.tenant_columns(name) else {
            return;
        };
        let short = object_name(name);
        let reached = pins.reached();
        let source_scope: Scope = (scope.iter())
            .filter(|source| Some(&source.reference) != target)
            .cloned()
            .collect();
        let from_source = |scope: &Scope, value: &Expr| {
            (analyzer.tenant_node(value, scope))
                .is_some_and(|(node, _)| Some(&node.0) != target && reached.contains(&node))
        };
        let tenant_table = self
            .schema
            .catalog()
            .is_tenant_table(&table_key(name, self.dialect));
        for clause in &merge.clauses {
            match &clause.action {
                MergeAction::Update(MergeUpdateExpr {
                    kind: MergeUpdateKind::Set(assignments),
                    ..
                }) => self.check_tenant_assignments(
                    name,
                    &short,
                    &tenant_columns,
                    assignments,
                    &|value| from_source(&scope, value),
                ),
                MergeAction::Insert(MergeInsertExpr {
                    columns,
                    kind: MergeInsertKind::Values(values),
                    ..
                }) if !tenant_table => {
                    let columns = (self.listed(name, columns).into_iter())
                        .map(Option::unwrap_or_default)
                        .collect::<Vec<_>>();
                    let rows = values.rows.iter().map(|row| row.iter().collect()).collect();
                    self.check_tenant_values(
                        name,
                        &short,
                        &tenant_columns,
                        (&columns, &rows),
                        &|value| from_source(&source_scope, value),
                    );
                }
                _ => {}
            }
        }
    }

    fn tenant_columns(&self, name: &ObjectName) -> Option<Vec<&str>> {
        let keys = self
            .schema
            .catalog()
            .tenant_keys(&table_key(name, self.dialect))?;
        let mut columns: Vec<&str> = keys.iter().flatten().map(String::as_str).collect();
        columns.sort_unstable();
        columns.dedup();
        Some(columns)
    }

    fn judges_tenancy(&self) -> bool {
        self.diag.enabled() && self.judges_names() && self.schema.catalog().has_tenancy()
    }

    fn check_tenant_insert(&self, insert: &Insert, name: &ObjectName) {
        let key = table_key(name, self.dialect);
        let catalog = self.schema.catalog();
        let Some(tenant_columns) = self.tenant_columns(name) else {
            return;
        };
        let short = object_name(name);
        if let Some(OnInsert::OnConflict(on_conflict)) = &insert.on {
            if let OnConflictAction::DoUpdate(update) = &on_conflict.action {
                let excluded = |value: &Expr| {
                    matches!(strip(value), Expr::CompoundIdentifier(parts)
                        if parts.len() == 2 && parts[0].value.eq_ignore_ascii_case("excluded"))
                };
                self.check_tenant_assignments(
                    name,
                    &short,
                    &tenant_columns,
                    &update.assignments,
                    &excluded,
                );
            }
        }
        if catalog.is_tenant_table(&key) {
            return;
        }
        let (columns, rows): (Vec<String>, Vec<Vec<&Expr>>) = match &insert.source {
            None => {
                let (columns, row) = assigned_values(&insert.assignments)
                    .map(|(column, value)| (object_name(column), value))
                    .unzip();
                (columns, vec![row])
            }
            Some(source) => {
                let columns = match insert.columns.is_empty() {
                    false => insert.columns.iter().map(object_name).collect(),
                    true => (self.schema.table(&key).into_iter().flatten())
                        .filter(|column| !column.invisible)
                        .map(|column| column.name.to_lowercase())
                        .collect(),
                };
                let mut rows = Vec::new();
                written_rows(&source.body, &mut rows);
                (columns, rows)
            }
        };
        let query = !matches!(
            insert.source.as_deref().map(|q| q.body.as_ref()),
            None | Some(SetExpr::Values(_))
        );
        let column = |value: &Expr| {
            query
                && matches!(
                    strip(value),
                    Expr::Identifier(_) | Expr::CompoundIdentifier(_)
                )
        };
        self.check_tenant_values(name, &short, &tenant_columns, (&columns, &rows), &column);
    }

    fn check_tenant_values(
        &self,
        name: &ObjectName,
        short: &str,
        tenant_columns: &[&str],
        (columns, rows): (&[String], &Vec<Vec<&Expr>>),
        also: &dyn Fn(&Expr) -> bool,
    ) {
        for tenant in tenant_columns {
            let at = columns
                .iter()
                .position(|column| column.eq_ignore_ascii_case(tenant));
            let from_parameter = at.is_some_and(|at| {
                rows.iter().all(|row| {
                    row.get(at)
                        .is_some_and(|value| self.names_tenant(value) || also(value))
                })
            });
            if !from_parameter {
                let _at = self.diag.at(name.span());
                self.diag.record(
                    Rule::TenantScope,
                    format!("INSERT into `{short}` does not set `{tenant}` from a parameter"),
                );
            }
        }
    }

    fn check_tenant_update(&self, update: &sqlparser::ast::Update) {
        let TableFactor::Table { name, .. } = &update.table.relation else {
            return;
        };
        let Some(tenant_columns) = self.tenant_columns(name) else {
            return;
        };
        let short = object_name(name);
        self.check_tenant_assignments(name, &short, &tenant_columns, &update.assignments, &|_| {
            false
        });
    }

    fn check_tenant_assignments(
        &self,
        name: &ObjectName,
        short: &str,
        tenant_columns: &[&str],
        assignments: &[Assignment],
        also: &dyn Fn(&Expr) -> bool,
    ) {
        for assignment in assignments {
            let AssignmentTarget::ColumnName(column) = &assignment.target else {
                continue;
            };
            let column = object_name(column);
            let tenant = tenant_columns
                .iter()
                .find(|key| key.eq_ignore_ascii_case(&column));
            if let Some(tenant) = tenant {
                if !self.names_tenant(&assignment.value) && !also(&assignment.value) {
                    let _at = self.diag.at(name.span());
                    self.diag.record(
                        Rule::TenantScope,
                        format!("UPDATE of `{short}` does not set `{tenant}` from a parameter"),
                    );
                }
            }
        }
    }

    fn read_joins(&self, table: &TableWithJoins, scope: &Scope, pins: &mut Pins) {
        if let TableFactor::NestedJoin {
            table_with_joins, ..
        } = &table.relation
        {
            self.read_joins(table_with_joins, scope, pins);
        }
        let mut left: Vec<String> = references(&table.relation);
        for join in &table.joins {
            if let TableFactor::NestedJoin {
                table_with_joins, ..
            } = &join.relation
            {
                self.read_joins(table_with_joins, scope, pins);
            }
            let right = references(&join.relation);
            let (constraint, holds) = match &join.join_operator {
                JoinOperator::Join(c)
                | JoinOperator::Inner(c)
                | JoinOperator::CrossJoin(c)
                | JoinOperator::StraightJoin(c) => (c, Holds::All),
                JoinOperator::Left(c) | JoinOperator::LeftOuter(c) => (c, Holds::Only(&right)),
                JoinOperator::Right(c) | JoinOperator::RightOuter(c) => (c, Holds::Except(&right)),
                _ => {
                    left.extend(right);
                    continue;
                }
            };
            match constraint {
                JoinConstraint::On(on) => {
                    for term in conjuncts(on) {
                        self.read_term(term, scope, holds, pins);
                    }
                }
                JoinConstraint::Using(names) => {
                    for ident in names.iter().filter_map(|name| name.0.last()?.as_ident()) {
                        let node = |reference: &String| {
                            self.tenant_node(&qualified(reference, ident), scope)
                        };
                        let earlier = left
                            .iter()
                            .rev()
                            .find(|reference| self.resolves(&qualified(reference, ident), scope));
                        let a = earlier.and_then(node);
                        if let (Some(a), Some(b)) = (a, right.first().and_then(node)) {
                            pins.link(&a, &b, holds);
                        }
                    }
                }
                _ => {}
            }
            left.extend(right);
        }
    }

    fn read_term(&self, term: &Expr, scope: &Scope, holds: Holds, pins: &mut Pins) {
        let (left, right): (&Expr, &Expr) = match strip(term) {
            Expr::BinaryOp {
                left,
                op: BinaryOperator::Eq,
                right,
            }
            | Expr::IsNotDistinctFrom(left, right) => (left, right),
            Expr::AnyOp {
                left,
                compare_op: BinaryOperator::Eq,
                right,
                ..
            } if self.names_tenant(right) => (left, right),
            Expr::In {
                target: InTarget::List(list),
                expr,
                negated: false,
                ..
            } => match list.as_slice() {
                [first, ..] if list.iter().all(|value| self.names_tenant(value)) => (expr, first),
                _ => return,
            },
            _ => return,
        };
        let node = |expr: &Expr| self.tenant_node(expr, scope);
        match (node(left), node(right)) {
            (Some(a), Some(b)) => pins.link(&a, &b, holds),
            (Some(a), None) if self.names_tenant(right) => pins.pin(a, holds),
            (None, Some(b)) if self.names_tenant(left) => pins.pin(b, holds),
            _ => {}
        }
    }

    fn names_tenant(&self, value: &Expr) -> bool {
        is_parameter(value) || !self.stored() && self.schema.catalog().is_session_value(value)
    }

    fn stored(&self) -> bool {
        self.view.as_ref().is_some_and(|view| view.stored)
    }

    fn carried_by(&self, table: &str) -> Option<&Carried> {
        match self.virtuals.contains_key(table) {
            true => self.virtuals.carried(table),
            false => self.schema.catalog().tenant_view(table, self.stored()),
        }
    }

    fn tenant_node(&self, expr: &Expr, scope: &Scope) -> Option<(Node, bool)> {
        let expr = match strip(expr) {
            Expr::Cast { expr, .. } => strip(expr),
            expr => expr,
        };
        let (reference, table, column) = self.locate_column(expr, scope)?;
        let outer = !scope.reads(&reference);
        let (column, keyed) = match self.carried_by(&table) {
            Some(carried) => {
                let column = self.column_key(&column);
                let keyed = carried.pinned.contains(&column)
                    || (carried.unpinned.iter())
                        .flat_map(|found| found.alternatives.iter().flatten().flatten())
                        .any(|(_, carrier)| *carrier == column);
                (column, keyed)
            }
            None if self.virtual_columns(&table).is_some() => (self.column_key(&column), false),
            None => {
                let keys = self.schema.catalog().tenant_keys(&table);
                let keyed =
                    keys.is_some_and(|keys| keys.iter().flatten().any(|key| *key == column));
                (column, keyed)
            }
        };
        Some(((reference, column), outer && keyed))
    }

    fn unpinned<'f>(
        &self,
        factors: impl Iterator<Item = &'f TableFactor>,
        scope: &Scope,
        pins: &Pins,
        verb: impl Fn(&str) -> &'static str,
    ) -> Vec<Unpinned<Node>> {
        let reached = pins.reached();
        let mut found = Vec::new();
        for factor in factors {
            let TableFactor::Table { name, alias, .. } = factor else {
                continue;
            };
            let reference = alias.as_ref().map_or_else(
                || object_name(name),
                |alias| alias.name.value.to_lowercase(),
            );
            let table = (scope.iter())
                .find(|source| source.reference == reference)
                .and_then(|source| source.table.named())
                .filter(|table| !self.virtuals.contains_key(table));
            let Some(table) = table else {
                continue;
            };
            let (short, verb) = (object_name(name), verb(&reference));
            let catalog = self.schema.catalog();
            let carried = catalog.tenant_view(table, self.stored());
            for inner in carried.iter().flat_map(|view| &view.unpinned) {
                let keys = inner.alternatives.iter().map(|key| {
                    let columns = key.iter().filter_map(|options| options.first());
                    columns.map(|(_, column)| column.as_str())
                });
                let message = format!(
                    "`{}` is {verb} through `{short}` without {}",
                    inner.table,
                    listed(&short, " = <parameter>", keys)
                );
                let inner = inner.clone().map(|(_, column)| (reference.clone(), column));
                found.push(Unpinned {
                    message,
                    span: factor.span(),
                    ..inner
                });
            }
            let Some(keys) = catalog.tenant_keys(table) else {
                continue;
            };
            let columns = || keys.iter().map(|key| key.iter().map(String::as_str));
            found.push(Unpinned {
                message: format!(
                    "`{short}` is {verb} without {}",
                    listed(&short, " = <parameter>", columns())
                ),
                key: listed(&short, "", columns()),
                table: short,
                span: factor.span(),
                alternatives: (keys.iter())
                    .map(|key| {
                        (key.iter())
                            .map(|column| vec![(reference.clone(), column.clone())])
                            .collect()
                    })
                    .collect(),
            });
        }
        for source in scope {
            let carried = source
                .table
                .named()
                .and_then(|table| self.virtuals.carried(table));
            for inner in carried.iter().flat_map(|carried| &carried.unpinned) {
                found.push(
                    inner
                        .clone()
                        .map(|(_, column)| (source.reference.clone(), column)),
                );
            }
        }
        found.retain(|found| {
            !found.alternatives.iter().any(|key| {
                key.iter()
                    .all(|options| options.iter().any(|node| reached.contains(node)))
            })
        });
        found
    }
}

impl Pins {
    fn pin(&mut self, (node, _): (Node, bool), holds: Holds) {
        if holds.covers(&node.0) {
            self.pinned.push(node);
        }
    }

    fn link(&mut self, a: &(Node, bool), b: &(Node, bool), holds: Holds) {
        for (from, to) in [(a, b), (b, a)] {
            if holds.covers(&to.0 .0) {
                if from.1 {
                    self.pinned.push(to.0.clone());
                }
                let arcs = self.arcs.entry(from.0.clone()).or_default();
                arcs.push(to.0.clone());
            }
        }
    }

    fn feeders(&self) -> Feeders {
        let mut feeders: HashMap<Node, Vec<Node>> = HashMap::new();
        for (from, to) in &self.arcs {
            for to in to {
                feeders.entry(to.clone()).or_default().push(from.clone());
            }
        }
        Feeders(feeders)
    }

    fn reached(&self) -> HashSet<Node> {
        let mut reached: HashSet<Node> = HashSet::new();
        let mut queue = self.pinned.clone();
        while let Some(node) = queue.pop() {
            if let Some(next) = self.arcs.get(&node) {
                queue.extend(next.iter().filter(|n| !reached.contains(*n)).cloned());
            }
            reached.insert(node);
        }
        reached
    }
}

struct Feeders(HashMap<Node, Vec<Node>>);

impl Feeders {
    fn reaching(&self, nodes: &[Node]) -> HashSet<Node> {
        let mut found: HashSet<Node> = HashSet::new();
        let mut queue = nodes.to_vec();
        while let Some(node) = queue.pop() {
            if let Some(next) = self.0.get(&node) {
                queue.extend(next.iter().filter(|n| !found.contains(*n)).cloned());
            }
            found.insert(node);
        }
        found
    }
}

fn body_selects(query: &Query, into: &mut Vec<*const Select>) -> bool {
    fn set(body: &SetExpr, into: &mut Vec<*const Select>) -> bool {
        match body {
            SetExpr::Select(select) => {
                into.push(&**select as *const Select);
                true
            }
            SetExpr::SetOperation { left, right, .. } => set(left, into) && set(right, into),
            SetExpr::Query(query) => body_selects(query, into),
            _ => false,
        }
    }
    query.limit_clause.is_none() && query.fetch.is_none() && set(&query.body, into)
}

pub(super) fn has_window(expr: &Expr) -> bool {
    let mut found = false;
    let _ = visit_expressions(expr, |expr| {
        found |= matches!(expr, Expr::Function(func) if func.over.is_some());
        ControlFlow::<()>::Continue(())
    });
    found
}

fn listed<'k>(
    table: &str,
    pin: &str,
    keys: impl Iterator<Item = impl Iterator<Item = &'k str>>,
) -> String {
    let keys: Vec<String> = keys
        .map(|key| {
            let columns: Vec<String> = key
                .map(|column| format!("`{table}.{column}{pin}`"))
                .collect();
            columns.join(" and ")
        })
        .collect();
    keys.join(" or ")
}

fn is_parameter(expr: &Expr) -> bool {
    match strip(expr) {
        Expr::Cast { expr, .. } => is_parameter(expr),
        Expr::Value(value) => matches!(value.value, Value::Placeholder(_)),
        _ => false,
    }
}

fn references(factor: &TableFactor) -> Vec<String> {
    match factor {
        TableFactor::NestedJoin {
            table_with_joins,
            alias: None,
        } => factors(table_with_joins)
            .filter_map(relation_name)
            .collect(),
        factor => relation_name(factor).into_iter().collect(),
    }
}

fn factors(table: &TableWithJoins) -> Box<dyn Iterator<Item = &TableFactor> + '_> {
    let all = std::iter::once(&table.relation).chain(table.joins.iter().map(|j| &j.relation));
    Box::new(all.flat_map(|factor| match factor {
        TableFactor::NestedJoin {
            table_with_joins,
            alias: None,
        } => factors(table_with_joins),
        factor => Box::new(std::iter::once(factor)),
    }))
}

fn qualified(reference: &str, ident: &Ident) -> Expr {
    Expr::CompoundIdentifier(vec![Ident::new(reference), ident.clone()])
}

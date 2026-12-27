use std::collections::BTreeSet;
use std::ops::{ControlFlow, Range};
use std::sync::{Arc, LazyLock, OnceLock};

use rayon::prelude::*;
use sqlparser::ast::{
    visit_expressions, AlterIndexOperation, AlterTable, AlterTableOperation, CheckConstraint,
    ColumnDef, ColumnOption, ColumnOptionDef, CommentObject, CreateIndex, CreateTable, Expr, Ident,
    IndexColumn, IndexType, Statement, TableConstraint, UserDefinedTypeRepresentation, Value,
};
use sqlparser::parser::Parser;

use crate::analyzer::{arrays_too_deep, parse_ddl, parse_function_without_hints, SqlDialect};
use crate::ddl;
use crate::values::{self};

use super::alter::changes_columns;
use super::columns::{add_values, is_key, unique_key};
use super::names::{fold, parts};
use super::policies::Change;
use super::state::{Commented, Loader, Op, OpKind, RawIndex, RawUnique, Taint, TypeDef, ViewTyper};
use super::TypeOverrides;
use super::{Arbiter, Catalog, ConflictKey, Index, IndexMethod, NameIndex, SkippedObject};

pub(super) static COLLATE: LazyLock<regex::Regex> =
    LazyLock::new(|| crate::regex(r#"(?i)\s+COLLATE\s+(?:"[^"]*"|[\w.]+)"#));

static IDENTITY_OPTIONS: LazyLock<regex::Regex> =
    LazyLock::new(|| crate::regex(r"(?i)\bAS\s+IDENTITY\s*\([^()]*\)"));

const KEYS_AND_NULLS: [&str; 7] = [
    "constraint",
    "primary",
    "unique",
    "foreign",
    "check",
    "null",
    "default",
];

fn leaves_its_name(action: &[String]) -> bool {
    let words: Vec<&str> = action.iter().map(String::as_str).collect();
    matches!(words.as_slice(), ["rename", ..] | ["set", "schema"])
}

fn statement_text(stmt: &ddl::Statement) -> String {
    const WIDTH: usize = 80;
    let text = stmt.sql().split_whitespace().collect::<Vec<_>>().join(" ");
    match text.char_indices().nth(WIDTH) {
        Some((at, _)) => format!("{}...", &text[..at]),
        None => text,
    }
}

static FK_ACTION_COLUMNS: LazyLock<regex::Regex> =
    LazyLock::new(|| crate::regex(r"(?i)\bON\s+DELETE\s+SET\s+(NULL|DEFAULT)\s*\([^()]*\)"));

static DROP_EXPRESSION: LazyLock<regex::Regex> =
    LazyLock::new(|| crate::regex(r"(?i)\bDROP\s+EXPRESSION(?:\s+IF\s+EXISTS)?\b"));

static DROP_INDEX_CONCURRENTLY: LazyLock<regex::Regex> =
    LazyLock::new(|| crate::regex(r"(?i)^\s*DROP\s+INDEX\s+CONCURRENTLY\b"));

static CASCADE: LazyLock<regex::Regex> = LazyLock::new(|| crate::regex(r"(?i)\bCASCADE\b"));

fn cascades(schema: &str) -> bool {
    CASCADE.find_iter(schema).any(|found| {
        let before = schema.get(..found.start()).unwrap_or_default();
        let word = before.split_whitespace().next_back().unwrap_or_default();
        !["delete", "update"]
            .iter()
            .any(|event| word.eq_ignore_ascii_case(event))
    })
}

const BATCH_BYTES: usize = 1 << 14;

struct Read<'a> {
    stmt: ddl::Statement<'a>,
    ops: Vec<OpKind>,
    skipped: Vec<SkippedObject>,
    search_path: Option<Vec<String>>,
}

impl<'a> Read<'a> {
    fn new(stmt: ddl::Statement<'a>, dialect: SqlDialect) -> Self {
        let (ops, skipped, search_path) = read_ops(&stmt, dialect);
        Self {
            stmt,
            ops,
            skipped,
            search_path,
        }
    }
}

type Ops = (Vec<OpKind>, Vec<SkippedObject>, Option<Vec<String>>);

pub(super) fn read_ops(stmt: &ddl::Statement, dialect: SqlDialect) -> Ops {
    let (mut ops, mut skipped) = (Vec::new(), Vec::new());
    let search_path = read_statement(stmt, dialect, &mut |op| ops.push(op), &mut skipped);
    (ops, skipped, search_path)
}

#[derive(Clone)]
pub(super) struct Reading {
    pub(super) loader: Loader,
    pending: Vec<Op>,
    skipped: Vec<SkippedObject>,
    path: Arc<Vec<String>>,
    statements_read: usize,
    last: Option<(Range<usize>, usize)>,
}

impl Reading {
    pub(super) fn new(loader: Loader) -> Self {
        Reading {
            loader,
            pending: Vec::new(),
            skipped: Vec::new(),
            path: Arc::new(vec!["public".to_string()]),
            statements_read: 0,
            last: None,
        }
    }

    pub(super) fn read<'a>(
        &mut self,
        source: &'a str,
        statements: impl IntoIterator<Item = ddl::Statement<'a>, IntoIter: Send>,
        dialect: SqlDialect,
        parallel: bool,
    ) {
        let Reading {
            loader,
            pending,
            skipped,
            path,
            statements_read,
            last,
        } = self;
        let mut apply = |read: Read| {
            if loader.exhausted() {
                skipped.push(("limit", format!("{} and later", statement_text(&read.stmt))));
                return false;
            }
            let (size, at) = (
                read.stmt.size(),
                read.stmt.range_in(source).unwrap_or_default(),
            );
            *statements_read += 1;
            *last = Some((at.clone(), size));
            if let Some(schemas) = read.search_path {
                loader.set_search_path(schemas.clone());
                *path = Arc::new(schemas);
                return true;
            }
            for kind in read.ops {
                let op = Op {
                    path: Arc::clone(path),
                    kind,
                    size,
                    at: at.clone(),
                };
                if !loader.apply(&op, false) {
                    pending.push(op);
                }
            }
            skipped.extend(read.skipped);
            true
        };
        let mut statements = statements.into_iter();
        if !parallel || rayon::current_thread_index().is_none() {
            for stmt in statements {
                if !apply(Read::new(stmt, dialect)) {
                    break;
                }
            }
            return;
        }
        let mut parsed = read_batch(&mut statements, dialect);
        let mut reading = true;
        while reading && !parsed.is_empty() {
            let mut next = Vec::new();
            reading = rayon::in_place_scope(|scope| {
                scope.spawn(|_| next = read_batch(&mut statements, dialect));
                parsed.into_iter().all(&mut apply)
            });
            parsed = next;
        }
    }

    fn extended(mut self, text: &str, dialect: SqlDialect) -> Option<Self> {
        let mut skipped = self.skipped.iter().chain(&self.loader.skipped);
        if skipped.any(|(kind, _)| *kind == "limit") {
            return None;
        }
        let mut statements = ddl::statements(text, matches!(dialect, SqlDialect::MySql(_)));
        if let Some((range, size)) = &self.last {
            let same = statements
                .by_ref()
                .nth(self.statements_read - 1)
                .is_some_and(|last| {
                    last.range_in(text).as_ref() == Some(range) && last.size() == *size
                });
            if !same {
                return None;
            }
        }
        if self.loader.postgres && self.loader.dependents.is_none() && cascades(text) {
            return None;
        }
        self.loader.allow(text);
        self.read(text, statements, dialect, true);
        Some(self)
    }

    fn finish(
        self,
        again: impl FnOnce(Arc<TypeOverrides>) -> Self,
    ) -> (Catalog, Vec<SkippedObject>) {
        let (mut loader, mut skipped) = self.applied();
        let linked = loader.linked_types();
        if linked != loader.overrides.linked {
            let overrides = Arc::new(TypeOverrides {
                linked,
                ..(*loader.overrides).clone()
            });
            if loader.has_views() {
                drop((loader, skipped));
                (loader, skipped) = again(overrides).applied();
            } else {
                loader.overrides = overrides;
                loader.cache = None;
            }
        }
        skipped.append(&mut loader.skipped);
        let mut catalog = loader.build();
        catalog.sources = loader.sources(&catalog);
        catalog.view_writes = loader.view_writes();
        if catalog.search_path.is_empty() {
            catalog.search_path.push("public".to_string());
        }
        catalog.index = NameIndex::new(&catalog);
        (catalog, skipped)
    }

    fn applied(self) -> (Loader, Vec<SkippedObject>) {
        let Reading {
            mut loader,
            pending,
            skipped,
            ..
        } = self;
        loader.run(pending);
        loader.resolve_foreign_keys();
        (loader, skipped)
    }
}

fn read_batch<'a>(
    statements: &mut impl Iterator<Item = ddl::Statement<'a>>,
    dialect: SqlDialect,
) -> Vec<Read<'a>> {
    let mut batch = Vec::new();
    let mut bytes = 0;
    while bytes < BATCH_BYTES {
        let Some(stmt) = statements.next() else { break };
        bytes += stmt.size();
        batch.push(stmt);
    }
    batch
        .into_par_iter()
        .map(|stmt| Read::new(stmt, dialect))
        .collect()
}

fn read_statement(
    stmt: &ddl::Statement,
    dialect: SqlDialect,
    push: &mut impl FnMut(OpKind),
    skipped: &mut Vec<SkippedObject>,
) -> Option<Vec<String>> {
    let postgres = matches!(dialect, SqlDialect::Postgres(_));
    if postgres {
        if let Some(schemas) = stmt.search_path() {
            return Some(schemas);
        }
        if let Some((table, names)) = stmt.unenforced_constraints() {
            for name in names {
                push(OpKind::Unenforce(table.clone(), name));
            }
            return None;
        }
        if let Some(not_null) = stmt.not_null_constraints() {
            for part in not_null.parts {
                match part {
                    ddl::Part::Rest(rest) => {
                        for rest in ddl::split_statements(&rest, false) {
                            read_statement(&rest, dialect, push, skipped);
                        }
                    }
                    ddl::Part::NotNull(constraint) => {
                        push(OpKind::NotNull(not_null.table.clone(), constraint));
                    }
                }
            }
            return None;
        }
        if let Some(text) = stmt.without_temporal_keys() {
            for rest in ddl::split_statements(&text, false) {
                read_statement(&rest, dialect, push, skipped);
            }
            return None;
        }
    }
    if let Some((name, module, args)) = (dialect == SqlDialect::Sqlite)
        .then(|| stmt.virtual_table())
        .flatten()
    {
        match virtual_table(&name, &module, &args) {
            Some(create) => push(OpKind::Table(Box::new(create), Vec::new())),
            None => skipped.push(("table", name)),
        }
        return None;
    }
    if stmt.is_create_table() {
        read_create_table(stmt, dialect, push, skipped);
        return None;
    }
    let commented = postgres || dialect == SqlDialect::Other("duckdb");
    let triggered = matches!(dialect, SqlDialect::Postgres(_) | SqlDialect::MySql(_));
    match stmt.created().map(str::to_ascii_lowercase).as_deref() {
        Some("domain") => read_domain(stmt, dialect, push),
        Some("type") => read_type(stmt, dialect, push, skipped),
        Some("view") => read_view(stmt, dialect, push, skipped),
        Some("function") if postgres => read_function(stmt, dialect, push),
        Some("extension") if postgres => read_extension(stmt, dialect, push),
        Some("policy") if postgres => read_policy(stmt, dialect, push, skipped),
        _ if commented && stmt.target("comment").is_some() => read_comment(stmt, dialect, push),
        Some("index") => read_index(stmt, dialect, push),
        None if postgres
            && stmt
                .tokens()
                .first()
                .is_some_and(|w| w.eq_ignore_ascii_case("do")) =>
        {
            read_block(stmt, push);
        }
        Some("sequence") if dialect == SqlDialect::MARIADB => read_sequence(stmt, dialect, push),
        _ if let Some(instead) = stmt
            .instead_of()
            .filter(|instead| postgres || (dialect == SqlDialect::Sqlite && !instead.rule)) =>
        {
            push(OpKind::InsteadOf(instead));
        }
        _ if let Some(trigger) = stmt.before_row_trigger().filter(|_| triggered) => {
            push(OpKind::RowTrigger(trigger));
        }
        _ if triggered || dialect == SqlDialect::Sqlite => {
            read_alter_or_drop(stmt, dialect, push, skipped);
        }
        _ => {}
    }
    None
}

fn read_create_table(
    stmt: &ddl::Statement,
    dialect: SqlDialect,
    push: &mut impl FnMut(OpKind),
    skipped: &mut Vec<SkippedObject>,
) {
    let postgres = matches!(dialect, SqlDialect::Postgres(_));
    let reads_like = postgres || matches!(dialect, SqlDialect::MySql(_));
    let (likes, text) = match reads_like.then(|| stmt.without_like(true)).flatten() {
        Some((text, likes)) => (likes, Some(text)),
        None => (Vec::new(), None),
    };
    let parsed = match &text {
        None => parse_ddl(&stmt.sql(), dialect)
            .or_else(|| parse_ddl(&without_fk_action_columns(&stmt.sql()), dialect))
            .or_else(|| parse_ddl(&stmt.without_constraints()?, dialect))
            .or_else(|| {
                let text = stmt.without_partitioning()?;
                parse_ddl(&text, dialect).or_else(|| {
                    let reduced = ddl::split_statements(&text, !postgres);
                    parse_ddl(&reduced.first()?.without_constraints()?, dialect)
                })
            }),
        Some(text) => parse_ddl(text, dialect).or_else(|| {
            let reduced = ddl::split_statements(text, false);
            parse_ddl(&reduced.first()?.without_constraints()?, dialect)
        }),
    };
    let parsed = parsed
        .and_then(|stmts| stmts.into_iter().next())
        .and_then(|stmt| match stmt {
            Statement::CreateTable(create)
                if create.columns.is_empty() && create.like.is_none() && create.query.is_some() =>
            {
                let query = create.query.as_ref()?;
                let exists = if create.if_not_exists {
                    "IF NOT EXISTS "
                } else {
                    ""
                };
                let sql = format!("CREATE VIEW {exists}{} AS {query}", create.name);
                parse_ddl(&sql, dialect)?.into_iter().next()
            }
            stmt => Some(stmt),
        });
    match parsed {
        Some(Statement::CreateView(view)) => push(OpKind::View(Box::new(view), true)),
        Some(Statement::CreateTable(create))
            if !create.columns.is_empty()
                || postgres
                || create.like.is_some()
                || !likes.is_empty() =>
        {
            let unread = (unread_keys(stmt, &create)).then(|| parts(&create.name, dialect));
            let create = match dialect {
                SqlDialect::COCKROACHDB => with_rowid(create),
                _ => create,
            };
            push(OpKind::Table(Box::new(enforced_checks(create)), likes));
            unread.map(OpKind::UnreadKey).into_iter().for_each(push);
        }
        Some(_) => {}
        None => skipped.push(("table", stmt.table_name())),
    }
}

fn unread_keys(stmt: &ddl::Statement, create: &CreateTable) -> bool {
    let written = stmt.tokens().into_iter().filter(|token| {
        token.eq_ignore_ascii_case("unique") || token.eq_ignore_ascii_case("primary")
    });
    let options = create.columns.iter().flat_map(|column| &column.options);
    let inline = options.filter(|option| is_key(option));
    let listed = create.constraints.iter().filter(|constraint| {
        matches!(
            constraint,
            TableConstraint::Unique(_) | TableConstraint::PrimaryKey(_)
        )
    });
    written.count() > inline.count() + listed.count()
}

fn read_sequence(stmt: &ddl::Statement, dialect: SqlDialect, push: &mut impl FnMut(OpKind)) {
    let name = stmt
        .name_parts_after("sequence")
        .iter()
        .map(|part| format!("`{}`", part.replace('`', "``")))
        .collect::<Vec<_>>()
        .join(".");
    let value = if stmt.has_word("unsigned") {
        "BIGINT UNSIGNED NOT NULL"
    } else {
        "BIGINT NOT NULL"
    };
    let sql = format!(
        "CREATE TABLE {name} (next_not_cached_value {value}, minimum_value {value}, \
         maximum_value {value}, start_value {value}, increment BIGINT NOT NULL, \
         cache_size BIGINT UNSIGNED NOT NULL, cycle_option TINYINT UNSIGNED NOT NULL, \
         cycle_count BIGINT NOT NULL)"
    );
    created(&sql, dialect)
        .into_iter()
        .for_each(|create| push(OpKind::Table(Box::new(create), Vec::new())));
}

fn read_expression(text: &str, dialect: SqlDialect) -> Option<Expr> {
    let parsed = parse_ddl(&format!("SELECT {text}"), dialect)?;
    visit_expressions(&parsed, |expr| ControlFlow::Break(expr.clone())).break_value()
}

fn read_domain(stmt: &ddl::Statement, dialect: SqlDialect, push: &mut impl FnMut(OpKind)) {
    let parser_dialect = dialect.parser_dialect();
    let parse_part = |text: &str| Parser::new(parser_dialect.as_ref()).try_with_sql(text).ok();
    let domain = stmt.domain();
    let domain = domain.filter(|(_, base)| !arrays_too_deep(base, dialect));
    let parsed = domain.and_then(|(name, base)| {
        let name = parse_part(&name)?.parse_object_name(false).ok()?;
        let base = parse_part(&base)?.parse_data_type().ok()?;
        Some((name, base))
    });
    if let Some((name, base)) = parsed {
        let mut checked = None;
        let mut not_null = stmt.domain_not_null();
        let checks = if stmt.has_word("collate") {
            Vec::new()
        } else {
            stmt.domain_checks()
        };
        let is_value = |ident: &Ident| ident.value.eq_ignore_ascii_case("value");
        let parsed = checks
            .iter()
            .filter_map(|text| read_expression(text, dialect));
        for expr in parsed {
            not_null |= values::rejects_null(&expr, &is_value);
            add_values(&mut checked, values::check_values(&expr, &is_value));
        }
        push(OpKind::Domain(name, base, checked, not_null));
    }
}

fn read_type(
    stmt: &ddl::Statement,
    dialect: SqlDialect,
    push: &mut impl FnMut(OpKind),
    skipped: &mut Vec<SkippedObject>,
) {
    let parsed = parse_ddl(&stmt.sql(), dialect).and_then(|stmts| stmts.into_iter().next());
    if parsed.is_none() {
        skipped.push(("statement", statement_text(stmt)));
    }
    if let Some(Statement::CreateType {
        name,
        representation: Some(representation),
    }) = parsed
    {
        let def = match representation {
            UserDefinedTypeRepresentation::Enum { labels } => {
                TypeDef::Enum(labels.into_iter().map(|label| label.value).collect())
            }
            UserDefinedTypeRepresentation::Composite { attributes } => TypeDef::Composite(
                attributes
                    .into_iter()
                    .map(|attr| (fold(&attr.name, dialect), attr.data_type))
                    .collect(),
            ),
            _ => return,
        };
        push(OpKind::Type(name, def));
    }
}

fn read_view(
    stmt: &ddl::Statement,
    dialect: SqlDialect,
    push: &mut impl FnMut(OpKind),
    skipped: &mut Vec<SkippedObject>,
) {
    let parsed = parse_ddl(&stmt.sql(), dialect)
        .or_else(|| parse_ddl(&stmt.without_check_option()?, dialect));
    match parsed.and_then(|stmts| stmts.into_iter().next()) {
        Some(Statement::CreateView(view)) => push(OpKind::View(Box::new(view), false)),
        _ => {
            skipped.push(("view", stmt.view_name()));
            if matches!(dialect, SqlDialect::Postgres(_)) {
                push(OpKind::Taint(
                    Taint::Relation,
                    stmt.name_parts_after("view"),
                ));
            }
        }
    }
}

fn read_function(stmt: &ddl::Statement, dialect: SqlDialect, push: &mut impl FnMut(OpKind)) {
    let parsed =
        parse_ddl(&stmt.sql(), dialect).or_else(|| parse_function_without_hints(&stmt.sql()));
    match parsed.and_then(|stmts| stmts.into_iter().next()) {
        Some(Statement::CreateFunction(create)) => push(OpKind::Function(Box::new(create))),
        _ => push(OpKind::Taint(
            Taint::Function,
            stmt.name_parts_after("function"),
        )),
    }
}

fn read_extension(stmt: &ddl::Statement, dialect: SqlDialect, push: &mut impl FnMut(OpKind)) {
    if let Some(Statement::CreateExtension(create)) =
        parse_ddl(&stmt.sql(), dialect).and_then(|stmts| stmts.into_iter().next())
    {
        push(OpKind::Extension(
            fold(&create.name, dialect),
            create.schema.map(|schema| fold(&schema, dialect)),
        ));
    }
}

fn read_policy(
    stmt: &ddl::Statement,
    dialect: SqlDialect,
    push: &mut impl FnMut(OpKind),
    skipped: &mut Vec<SkippedObject>,
) {
    match parse_ddl(&stmt.sql(), dialect).and_then(|stmts| stmts.into_iter().next()) {
        Some(Statement::CreatePolicy(create)) => {
            let table = parts(&create.table_name, dialect);
            push(OpKind::Policy(table, Box::new(Change::Create(create))));
        }
        _ => unread_policy(stmt, push, skipped),
    }
}

fn unread_policy(
    stmt: &ddl::Statement,
    push: &mut impl FnMut(OpKind),
    skipped: &mut Vec<SkippedObject>,
) {
    skipped.push(("statement", statement_text(stmt)));
    let table = stmt.name_parts_after("on");
    push(OpKind::Policy(table, Box::new(Change::Unknown)));
}

fn read_comment(stmt: &ddl::Statement, dialect: SqlDialect, push: &mut impl FnMut(OpKind)) {
    if let Some(Statement::Comment {
        object_type,
        object_name,
        comment,
        ..
    }) = parse_ddl(&stmt.sql(), SqlDialect::POSTGRES).and_then(|stmts| stmts.into_iter().next())
    {
        let mut name = parts(&object_name, dialect);
        let target = match object_type {
            CommentObject::Table
            | CommentObject::View
            | CommentObject::MaterializedView
            | CommentObject::ForeignTable => Some(Commented::Relation(name)),
            CommentObject::Column => name
                .pop()
                .filter(|_| !name.is_empty())
                .map(|column| Commented::Column(name, column)),
            _ => None,
        };
        let text = comment.filter(|text| !text.is_empty());
        let text = text.map(String::into_boxed_str);
        (target.into_iter()).for_each(|target| push(OpKind::Comment(target, text.clone())));
    }
}

fn read_index(stmt: &ddl::Statement, dialect: SqlDialect, push: &mut impl FnMut(OpKind)) {
    if let Some(Statement::CreateIndex(index)) =
        parse_ddl(&stmt.sql(), dialect).and_then(|stmts| stmts.into_iter().next())
    {
        let name = index
            .name
            .as_ref()
            .and_then(|name| name.0.last()?.as_ident());
        let key = unique_key(name, &index.columns, dialect);
        let method = match index.using {
            None | Some(IndexType::BTree) => IndexMethod::BTree,
            Some(IndexType::Hash) => IndexMethod::Hash,
            Some(IndexType::GIN | IndexType::GiST) if index.columns.iter().all(trigram) => {
                IndexMethod::Trigram
            }
            Some(_) => IndexMethod::Other,
        };
        let parts_of = index.columns.iter().map(|column| &column.column.expr);
        let columns = parts_of.clone().map(|expr| match expr {
            Expr::Identifier(ident) => Some(fold(ident, dialect)),
            _ => None,
        });
        let identifiers = |exprs: &mut dyn Iterator<Item = &Expr>| {
            let mut found = Vec::new();
            for expr in exprs {
                let _ = visit_expressions(expr, |expr| {
                    if let Expr::Identifier(ident) = expr {
                        found.push(fold(ident, dialect));
                    }
                    ControlFlow::<()>::Continue(())
                });
            }
            found
        };
        let reads = identifiers(&mut parts_of.filter(|expr| !matches!(expr, Expr::Identifier(_))));
        let predicate = identifiers(&mut index.predicate.iter());
        let table = parts(&index.table_name, dialect);
        push(match (index.unique, &index.predicate, key) {
            (true, None, Some(key)) => OpKind::UniqueIndex(
                table,
                RawUnique {
                    constraint: false,
                    ..key
                },
            ),
            _ => OpKind::Index(
                table,
                RawIndex {
                    name: name.map(|name| fold(name, dialect)),
                    predicate,
                    index: Index {
                        columns: columns.collect(),
                        reads,
                        method,
                        conflict_key: conflict_key(&index, dialect),
                    },
                },
            ),
        });
    } else if stmt.has_word("unique") {
        push(OpKind::UnreadKey(stmt.name_parts_after("on")));
    }
}

fn conflict_key(index: &CreateIndex, dialect: SqlDialect) -> Option<ConflictKey> {
    let columns = index.columns.iter().map(|column| {
        let expr = match &column.column.expr {
            Expr::Collate { expr, .. } => expr,
            expr => expr,
        };
        match expr {
            Expr::Identifier(ident) => Some(fold(ident, dialect)),
            Expr::Value(value) => match &value.value {
                Value::SingleQuotedString(name) => Some(name.to_lowercase()),
                _ => None,
            },
            _ => None,
        }
    });
    let arbiter = match index.predicate {
        Some(_) => Arbiter::PartialKey,
        None => Arbiter::Key,
    };
    let columns = columns.collect::<Option<_>>().filter(|_| index.unique)?;
    Some(ConflictKey { columns, arbiter })
}

fn read_block(stmt: &ddl::Statement, push: &mut impl FnMut(OpKind)) {
    let text = stmt.sql();
    let words = text.split(|c: char| !(c.is_alphanumeric() || matches!(c, '_' | '.' | '"')));
    let adds_key =
        |word: &str| word.eq_ignore_ascii_case("unique") || word.eq_ignore_ascii_case("primary");
    if words.clone().any(adds_key) {
        for name in words.collect::<BTreeSet<&str>>() {
            push(OpKind::UnreadKey(ddl::name_path(name)));
        }
    }
}

fn trigram(column: &IndexColumn) -> bool {
    let class = column.operator_class.as_ref();
    class
        .and_then(|class| class.0.last()?.as_ident())
        .is_some_and(|class| {
            matches!(
                class.value.to_ascii_lowercase().as_str(),
                "gin_trgm_ops" | "gist_trgm_ops"
            )
        })
}

fn without_fk_action_columns(sql: &str) -> String {
    FK_ACTION_COLUMNS
        .replace_all(sql, "ON DELETE SET $1")
        .into_owned()
}

fn attributes(stmt: &ddl::Statement, dialect: SqlDialect) -> Option<AlterTable> {
    match parse_ddl(&stmt.composite_as_table(), dialect).and_then(|stmts| stmts.into_iter().next())
    {
        Some(Statement::AlterTable(alter)) => Some(alter),
        _ => None,
    }
}

pub(super) fn read_alter_or_drop(
    stmt: &ddl::Statement,
    dialect: SqlDialect,
    push: &mut impl FnMut(OpKind),
    skipped: &mut Vec<SkippedObject>,
) {
    let parsed = || {
        let sql = stmt.sql();
        parse_ddl(&sql, dialect)
            .or_else(|| parse_ddl(&COLLATE.replace_all(&sql, ""), dialect))
            .or_else(|| parse_ddl(&without_fk_action_columns(&sql), dialect))
            .or_else(|| parse_ddl(&DROP_EXPRESSION.replace_all(&sql, "DROP DEFAULT"), dialect))
            .or_else(|| {
                parse_ddl(
                    &DROP_INDEX_CONCURRENTLY.replace(&sql, "DROP INDEX"),
                    dialect,
                )
            })
            .or_else(|| parse_ddl(&IDENTITY_OPTIONS.replace_all(&sql, "AS IDENTITY"), dialect))
            .or_else(|| {
                let unstarred = stmt
                    .without_inherited_star()
                    .filter(|_| matches!(dialect, SqlDialect::Postgres(_)));
                unstarred.and_then(|sql| parse_ddl(&sql, dialect))
            })
            .or_else(|| {
                let listed = stmt
                    .respelled_mysql_alter()
                    .filter(|_| matches!(dialect, SqlDialect::MySql(_)));
                listed.and_then(|sql| parse_ddl(&sql, dialect))
            })
            .and_then(|stmts| stmts.into_iter().next())
    };
    if let (SqlDialect::MySql(_), Some(_)) = (dialect, stmt.target("rename")) {
        if let Some(Statement::RenameTable(renames)) = parsed() {
            let sql: String = renames
                .iter()
                .map(|r| format!("ALTER TABLE {} RENAME TO {};", r.old_name, r.new_name))
                .collect();
            for alter in ddl::split_statements(&sql, true) {
                read_alter_or_drop(&alter, dialect, push, skipped);
            }
        }
        return;
    }
    if let Some((kind, name, action)) = stmt.target_and_action("alter") {
        if action.first().is_some_and(|word| word == "attach") {
            push(OpKind::UnreadKey(stmt.name_parts_after("partition")));
        }
        match (kind.as_str(), parsed()) {
            ("table", Some(Statement::AlterTable(mut alter))) => {
                alter.operations.retain(|op| {
                    !matches!(op, AlterTableOperation::AddConstraint {
                        constraint: TableConstraint::Check(check),
                        ..
                    } if unenforced(check))
                });
                for op in &mut alter.operations {
                    if let AlterTableOperation::AddColumn { column_def, .. } = op {
                        enforced_column(column_def);
                    }
                }
                if !alter.operations.is_empty() {
                    push(OpKind::AlterTable(Box::new(alter)));
                }
            }
            ("table", _)
                if matches!(dialect, SqlDialect::MySql(_))
                    && action.first().is_some_and(|w| w == "comment") =>
            {
                if let Some(text) = stmt.tokens().last().and_then(|quoted| mysql_string(quoted)) {
                    let text = (!text.is_empty()).then(|| text.into_boxed_str());
                    push(OpKind::Comment(Commented::Relation(name), text));
                }
            }
            ("table", _) if changes_columns(&action, stmt.has_word("type")) => {
                push(OpKind::Taint(Taint::Relation, name));
            }
            ("table", _) if KEYS_AND_NULLS.iter().any(|word| stmt.has_word(word)) => {
                push(OpKind::UnreadKey(name));
                skipped.push(("statement", statement_text(stmt)));
            }
            ("table", _) => {}
            ("type", Some(Statement::AlterType(alter))) => push(OpKind::AlterType(alter)),
            (
                "index",
                Some(Statement::AlterIndex {
                    name,
                    operation: AlterIndexOperation::RenameIndex { index_name },
                }),
            ) => push(OpKind::RenameIndex(
                parts(&name, dialect),
                parts(&index_name, dialect).pop().unwrap_or_default(),
            )),
            ("policy", Some(Statement::AlterPolicy(alter)))
                if matches!(dialect, SqlDialect::Postgres(_)) =>
            {
                let table = parts(&alter.table_name, dialect);
                push(OpKind::Policy(table, Box::new(Change::Alter(alter))));
            }
            ("policy", _) if matches!(dialect, SqlDialect::Postgres(_)) => {
                unread_policy(stmt, push, skipped);
            }
            ("domain", _) if action.iter().any(|w| w == "constraint") => {
                push(OpKind::Taint(Taint::Type, name));
            }
            ("type", _) if action.first().is_some_and(|w| w == "owner") => {}
            ("type", _) if stmt.has_word("attribute") => match attributes(stmt, dialect) {
                Some(alter) => push(OpKind::AlterComposite(Box::new(alter))),
                None => push(OpKind::Taint(Taint::Type, name)),
            },
            ("type", _) => push(OpKind::Taint(Taint::Type, name)),
            ("view", _) if leaves_its_name(&action) => {
                push(OpKind::Taint(Taint::Relation, name));
            }
            ("function", _) if action.first().is_some_and(|w| w == "rename") => {
                push(OpKind::Taint(Taint::Function, name));
            }
            _ => {}
        }
    } else if let Some((kind, name)) = stmt.target("drop") {
        match parsed() {
            Some(
                drop @ (Statement::Drop { .. }
                | Statement::DropFunction(_)
                | Statement::DropDomain(_)
                | Statement::DropExtension(_)),
            ) => {
                push(OpKind::Drop(Box::new(drop)));
            }
            Some(Statement::DropPolicy(drop)) if matches!(dialect, SqlDialect::Postgres(_)) => {
                let table = parts(&drop.table_name, dialect);
                push(OpKind::Policy(table, Box::new(Change::Drop(drop.name))));
            }
            Some(Statement::DropRule(drop)) => push(OpKind::DropTrigger(
                vec![fold(&drop.name, dialect)],
                Some(parts(&drop.table_name, dialect)),
            )),
            Some(Statement::DropTrigger(drop)) => push(OpKind::DropTrigger(
                parts(&drop.trigger_name, dialect),
                drop.table_name.map(|table| parts(&table, dialect)),
            )),
            _ if matches!(kind.as_str(), "table" | "view" | "materialized") => {
                push(OpKind::Taint(Taint::Relation, name));
            }
            _ if kind == "type" => push(OpKind::Taint(Taint::Type, name)),
            _ => {}
        }
    }
}

pub(super) const BUILTIN_SQL: &str = concat!(
    include_str!("builtin_catalog.sql"),
    include_str!("pg_catalog_views.sql")
);

pub(crate) fn load_with(
    schema_sql: &str,
    dialect: &str,
    overrides: Arc<TypeOverrides>,
    parallel: bool,
    view_typer: ViewTyper,
) -> (Catalog, Vec<SkippedObject>) {
    let dialect = SqlDialect::from_name(dialect);
    let read = |overrides| fresh(schema_sql, dialect, overrides, parallel, view_typer);
    read(overrides).finish(read)
}

fn fresh(
    schema_sql: &str,
    dialect: SqlDialect,
    overrides: Arc<TypeOverrides>,
    parallel: bool,
    view_typer: ViewTyper,
) -> Reading {
    let mut reading = begin(schema_sql, dialect, overrides, view_typer);
    let statements = ddl::statements(schema_sql, matches!(dialect, SqlDialect::MySql(_)));
    reading.read(schema_sql, statements, dialect, parallel);
    reading
}

pub(super) fn begin(
    schema_sql: &str,
    dialect: SqlDialect,
    overrides: Arc<TypeOverrides>,
    view_typer: ViewTyper,
) -> Reading {
    static BUILTIN: OnceLock<Loader> = OnceLock::new();
    let builtin = || {
        let mut reading = Reading::new(Loader::new(SqlDialect::POSTGRES, view_typer));
        let builtin = ddl::statements(BUILTIN_SQL, false);
        reading.read(BUILTIN_SQL, builtin, SqlDialect::POSTGRES, false);
        let mut loader = reading.loader;
        loader.run(reading.pending);
        loader.search_path = vec!["public".to_string()];
        loader.defined.clear();
        loader
    };
    let mut loader = if matches!(dialect, SqlDialect::Postgres(_)) {
        BUILTIN.get_or_init(builtin).fork()
    } else {
        Loader::new(dialect, view_typer)
    };
    loader.dialect = dialect;
    loader.overrides = overrides;
    loader.allow(schema_sql);
    loader.dependents = (loader.postgres && cascades(schema_sql)).then(Box::default);
    Reading::new(loader)
}

pub(crate) fn load_all(
    schemas: &[&str],
    dialect: &str,
    overrides: Arc<TypeOverrides>,
    view_typer: ViewTyper,
) -> Vec<(Catalog, Vec<SkippedObject>)> {
    let mut family = Family {
        view_typer,
        schemas,
        dialect: SqlDialect::from_name(dialect),
        overrides,
        extended_by: vec![Vec::new(); schemas.len()],
        loaded: schemas.iter().map(|_| OnceLock::new()).collect(),
    };
    let mut roots = Vec::new();
    for (at, schema) in schemas.iter().enumerate() {
        let base = (0..schemas.len())
            .filter(|&other| schemas[other].len() < schema.len())
            .filter(|&other| schema.starts_with(schemas[other]))
            .max_by_key(|&other| schemas[other].len());
        match base {
            Some(base) => family.extended_by[base].push(at),
            None => roots.push(at),
        }
    }
    rayon::scope(|scope| {
        for at in roots {
            let family = &family;
            scope.spawn(move |scope| family.load(scope, at, None));
        }
    });
    family
        .loaded
        .into_iter()
        .filter_map(OnceLock::into_inner)
        .collect()
}

struct Family<'a> {
    view_typer: ViewTyper,
    schemas: &'a [&'a str],
    dialect: SqlDialect,
    overrides: Arc<TypeOverrides>,
    extended_by: Vec<Vec<usize>>,
    loaded: Vec<OnceLock<(Catalog, Vec<SkippedObject>)>>,
}

impl<'a> Family<'a> {
    fn load<'s>(&'s self, scope: &rayon::Scope<'s>, at: usize, base: Option<Reading>) {
        let schema = self.schemas[at];
        let read = |overrides| fresh(schema, self.dialect, overrides, true, self.view_typer);
        let reading = base
            .and_then(|base| base.extended(schema, self.dialect))
            .unwrap_or_else(|| read(Arc::clone(&self.overrides)));
        for &next in &self.extended_by[at] {
            let base = reading.clone();
            scope.spawn(move |scope| self.load(scope, next, Some(base)));
        }
        let _ = self.loaded[at].set(reading.finish(read));
    }
}

fn virtual_table(name: &str, module: &str, args: &[Vec<String>]) -> Option<CreateTable> {
    let module = module.to_ascii_lowercase();
    let column = |arg: &[String]| arg.iter().find(|token| *token != "+").cloned();
    let (columns, hidden) = match module.as_str() {
        "fts3" | "fts4" | "fts5" => {
            let mut columns: Vec<String> = args
                .iter()
                .filter(|arg| {
                    !arg.iter().any(|token| token == "=")
                        && !arg[0].eq_ignore_ascii_case("tokenize")
                })
                .filter_map(|arg| column(arg))
                .collect();
            let hidden = if module == "fts5" {
                "rank REAL"
            } else {
                "docid INTEGER NOT NULL"
            };
            columns.push(hidden.to_string());
            (columns, hidden.split(' ').next())
        }
        "rtree" | "rtree_i32" => {
            let coordinate = if module == "rtree" { "REAL" } else { "INTEGER" };
            let columns = args
                .iter()
                .enumerate()
                .map(|(at, arg)| {
                    let name = column(arg)?;
                    Some(if at == 0 {
                        format!("{name} INTEGER NOT NULL")
                    } else if arg[0] == "+" {
                        name
                    } else {
                        format!("{name} {coordinate} NOT NULL")
                    })
                })
                .collect::<Option<Vec<_>>>()?;
            (columns, None)
        }
        _ => return None,
    };
    let sql = format!("CREATE TABLE {name} ({})", columns.join(", "));
    let mut create = created(&sql, SqlDialect::Sqlite)?;
    for column in &mut create.columns {
        if hidden.is_some_and(|hidden| column.name.value.eq_ignore_ascii_case(hidden)) {
            column.options.push(ColumnOptionDef {
                name: None,
                option: ColumnOption::Invisible,
            });
        }
    }
    Some(create)
}

fn created(sql: &str, dialect: SqlDialect) -> Option<CreateTable> {
    let Some(Statement::CreateTable(create)) =
        parse_ddl(sql, dialect).and_then(|stmts| stmts.into_iter().next())
    else {
        return None;
    };
    Some(create)
}

fn mysql_string(quoted: &str) -> Option<String> {
    let quote = quoted.chars().next().filter(|c| matches!(c, '\'' | '"'))?;
    let inner = quoted.strip_prefix(quote)?.strip_suffix(quote)?;
    let mut text = String::new();
    let mut chars = inner.chars();
    while let Some(c) = chars.next() {
        match c {
            '\\' => text.extend(chars.next()),
            c if c == quote => text.extend(chars.next()),
            c => text.push(c),
        }
    }
    Some(text)
}

fn unenforced(check: &CheckConstraint) -> bool {
    check.enforced == Some(false)
}

fn with_rowid(mut create: CreateTable) -> CreateTable {
    let keyed = create
        .columns
        .iter()
        .flat_map(|column| &column.options)
        .any(|option| matches!(option.option, ColumnOption::PrimaryKey(_)))
        || create
            .constraints
            .iter()
            .any(|constraint| matches!(constraint, TableConstraint::PrimaryKey(_)));
    let rowid = created(
        "CREATE TABLE t (rowid INT8 NOT NULL UNIQUE DEFAULT unique_rowid())",
        SqlDialect::COCKROACHDB,
    )
    .and_then(|table| table.columns.into_iter().next());
    if let Some(mut rowid) = rowid.filter(|_| !keyed) {
        let taken = |name: &str| {
            create
                .columns
                .iter()
                .any(|column| column.name.value == name)
        };
        let numbered = (1..).map(|n| format!("rowid_{n}"));
        rowid.name.value = std::iter::once("rowid".to_string())
            .chain(numbered)
            .find(|name| !taken(name))
            .unwrap_or_default();
        rowid.options.push(ColumnOptionDef {
            name: None,
            option: ColumnOption::Invisible,
        });
        create.columns.push(rowid);
    }
    create
}

fn enforced_checks(mut create: CreateTable) -> CreateTable {
    create.constraints.retain(
        |constraint| !matches!(constraint, TableConstraint::Check(check) if unenforced(check)),
    );
    create.columns.iter_mut().for_each(enforced_column);
    create
}

fn enforced_column(column: &mut ColumnDef) {
    column.options.retain(
        |option| !matches!(&option.option, ColumnOption::Check(check) if unenforced(check)),
    );
}

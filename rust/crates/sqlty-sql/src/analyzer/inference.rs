use sqlparser::ast::{BinaryOperator, UnaryOperator};

use super::dialect::SqlDialect;
use super::sql_type::type_base;
use super::versions::release;
use crate::catalog::Server;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum RuleType {
    Sql(&'static str),
    Any,
    Unknown,
    Left,
    Right,
    Common,
    Promote,
    PromoteToDecimal,
    PromoteLeft,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum RuleNullability {
    Operands,
    Nullable,
    NonNull,
    ShortCircuit,
    NonzeroDivisor,
}

/// An inference rule as `sqlty check --explain` reports it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RuleRef {
    /// Unique, such as `postgres.json.arrow-jsonb`.
    pub id: &'static str,
    /// The documentation the rule follows: name, version and section.
    pub reference: &'static str,
    /// Why the rule types the operator or function so, in one sentence.
    pub reasoning: &'static str,
    references: References,
    server: Option<(SqlDialect, u32)>,
}

impl RuleRef {
    pub(crate) fn for_server(self, dialect: SqlDialect, oldest: u32) -> Self {
        Self {
            reference: self
                .references
                .of(dialect)
                .map_or(self.references.all, |cited| cited.text),
            server: Some((dialect, oldest)),
            ..self
        }
    }

    /// The URL of the documentation page the rule follows, for the dialect it was read in
    /// and the oldest server version its database allows (`r[sql.docs-version]`); `None`
    /// when the rule does not cite that dialect.
    #[must_use]
    pub fn docs(&self) -> Option<String> {
        let (dialect, oldest) = self.server?;
        let cited = self.references.of(dialect)?;
        Some(crate::docs::link(dialect, cited.docs, cited.since, oldest))
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct References {
    pub(crate) all: &'static str,
    pub(crate) each: &'static [Cited],
}

impl References {
    fn of(&self, dialect: SqlDialect) -> Option<&'static Cited> {
        self.each.iter().find(|cited| cited.dialect == dialect)
    }

    fn hold(&self, dialect: SqlDialect, oldest: u32) -> bool {
        oldest == 0
            || self
                .of(dialect)
                .is_none_or(|cited| cited.since <= oldest && oldest < cited.before)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Cited {
    pub(crate) dialect: SqlDialect,
    pub(crate) text: &'static str,
    pub(crate) docs: &'static str,
    pub(crate) since: u32,
    pub(crate) before: u32,
}

pub(crate) fn extension_name(bit: u32) -> Option<&'static str> {
    EXTENSION_NAMES.get(bit.trailing_zeros() as usize).copied()
}

#[derive(Debug)]
pub(crate) struct BinaryRule {
    pub(crate) id: &'static str,
    pub(crate) references: References,
    pub(crate) reasoning: &'static str,
    dialects: &'static [SqlDialect],
    left: Option<u128>,
    right: Option<u128>,
    pub(crate) result: RuleType,
    pub(crate) nullability: RuleNullability,
    left_parameter: Option<&'static str>,
    right_parameter: Option<&'static str>,
    extension: u32,
}

impl BinaryRule {
    pub(crate) fn explained(&self) -> RuleRef {
        RuleRef {
            id: self.id,
            reference: self.references.all,
            reasoning: self.reasoning,
            references: self.references,
            server: None,
        }
    }

    pub(crate) fn parameter(
        &self,
        dialect: SqlDialect,
        server: Server,
        left: bool,
        other: Option<Operand>,
    ) -> Option<&'static str> {
        let (parameter, other_types) = if left {
            (self.left_parameter, self.right)
        } else {
            (self.right_parameter, self.left)
        };
        parameter.filter(|_| self.in_dialect(dialect, server) && admits(other_types, other))
    }

    pub(crate) fn in_dialect(&self, dialect: SqlDialect, server: Server) -> bool {
        (self.dialects.is_empty() || self.dialects.contains(&dialect))
            && server.extensions.admit(self.extension)
            && self.references.hold(dialect, server.oldest)
    }

    pub(crate) fn reads_left(&self) -> bool {
        self.left.is_some()
    }

    pub(crate) fn reads_right(&self) -> bool {
        self.right.is_some()
    }

    pub(crate) fn applies(
        &self,
        dialect: SqlDialect,
        server: Server,
        left: Option<Operand>,
        right: Option<Operand>,
    ) -> bool {
        self.in_dialect(dialect, server) && admits(self.left, left) && admits(self.right, right)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Returns {
    Void,
    Arg(usize),
    Same(usize),
    Elem(usize),
    ArrayOf(usize),
    FirstKnown,
    Branches(usize),
    StrToDate(usize),
    DatePart(usize),
    Bound,
    Mean,
    Real,
    Scaled,
    Trunc(usize),
    DateAdd,
    TimestampAdd,
    Integral,
    AtZone(usize),
    Series,
    Text(usize),
    Random,
    Range(usize),
    Multirange(usize),
    Sequence(usize),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum FunctionType {
    Sql(&'static str),
    Any,
    Unknown,
    Code,
    Argument(usize),
    ArgumentAs(&'static str),
    Returns(Returns),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum FunctionNullability {
    NonNull,
    Nullable,
    Aggregate,
    Strict,
    AllArguments,
    Leading(usize),
    Code,
}

#[derive(Debug)]
pub(crate) struct FunctionRule {
    pub(crate) id: &'static str,
    pub(crate) references: References,
    pub(crate) reasoning: &'static str,
    dialects: &'static [SqlDialect],
    argument: Option<u128>,
    second: Option<u128>,
    any: Option<u128>,
    any_from: usize,
    any_to: usize,
    pub(crate) result: FunctionType,
    pub(crate) nullability: FunctionNullability,
    pub(crate) extension: u32,
}

impl FunctionRule {
    pub(crate) fn explained(&self) -> RuleRef {
        RuleRef {
            id: self.id,
            reference: self.references.all,
            reasoning: self.reasoning,
            references: self.references,
            server: None,
        }
    }

    pub(crate) fn reads(&self, position: usize) -> bool {
        let predicate = if position == 0 {
            self.argument
        } else {
            self.second
        };
        let typed_by_first = matches!(
            self.result,
            FunctionType::ArgumentAs(_) | FunctionType::Code
        );
        predicate.is_some()
            || self.result == FunctionType::Argument(position)
            || (position == 0 && typed_by_first)
    }

    pub(crate) fn reads_all(&self) -> bool {
        self.any.is_some()
    }

    pub(crate) fn applies(
        &self,
        dialect: SqlDialect,
        server: Server,
        argument: Option<Operand>,
        second: Option<Operand>,
        all: &[Option<Operand>],
    ) -> bool {
        self.available(dialect, server)
            && admits(self.argument, argument)
            && admits(self.second, second)
            && self.any.is_none_or(|_| {
                all.iter()
                    .take(self.any_to)
                    .skip(self.any_from)
                    .any(|&operand| admits(self.any, operand))
            })
    }
}

impl FunctionRule {
    pub(crate) fn flavored(&self) -> bool {
        let flavor = |dialect| matches!(dialect, &SqlDialect::MARIADB | &SqlDialect::COCKROACHDB);
        !self.dialects.is_empty() && self.dialects.iter().all(flavor)
    }

    pub(crate) fn available(&self, dialect: SqlDialect, server: Server) -> bool {
        (self.dialects.is_empty() || self.dialects.contains(&dialect))
            && server.extensions.admit(self.extension)
            && self.references.hold(dialect, server.oldest)
    }
}

pub(crate) fn typed_by_rule(name: &str, dialect: SqlDialect, server: Server) -> bool {
    function_rules(name).iter().any(|rule| {
        rule.argument.is_none()
            && rule.second.is_none()
            && rule.any.is_none()
            && rule.available(dialect, server)
    })
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Operand(u128);

pub(crate) fn operand(sql: Option<&str>) -> Option<Operand> {
    sql.map(|sql| Operand(type_bit(type_base(sql)) | type_bit(sql)))
}

fn admits(types: Option<u128>, operand: Option<Operand>) -> bool {
    types.is_none_or(|types| operand.is_some_and(|Operand(bit)| types & (bit | KNOWN) != 0))
}

include!(concat!(env!("OUT_DIR"), "/inference_rules.rs"));

#[cfg(test)]
#[cfg_attr(coverage_nightly, coverage(off))]
pub(super) mod tests {
    use std::alloc::{GlobalAlloc, Layout, System};
    use std::cell::Cell;
    use std::time::Instant;

    use sqlparser::ast::Statement;
    use sqlparser::dialect::PostgreSqlDialect;
    use sqlparser::parser::Parser;

    use super::*;
    use crate::analyzer::security;
    use crate::catalog::Extensions;
    use crate::migrations::subjects;
    use crate::rule_patterns::Conditions;

    struct CountingAllocator;

    thread_local! {
        static COUNTING: Cell<bool> = const { Cell::new(false) };
        static ALLOCATIONS: Cell<usize> = const { Cell::new(0) };
    }

    // SAFETY: every call is forwarded to the system allocator unchanged.
    unsafe impl GlobalAlloc for CountingAllocator {
        unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
            if COUNTING.with(Cell::get) {
                ALLOCATIONS.with(|count| count.set(count.get() + 1));
            }
            unsafe { System.alloc(layout) }
        }

        unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
            unsafe { System.dealloc(ptr, layout) }
        }
    }

    #[global_allocator]
    static ALLOCATOR: CountingAllocator = CountingAllocator;

    pub(crate) fn allocations(run: impl FnOnce()) -> usize {
        let before = ALLOCATIONS.with(Cell::get);
        COUNTING.with(|counting| counting.set(true));
        run();
        COUNTING.with(|counting| counting.set(false));
        ALLOCATIONS.with(Cell::get) - before
    }

    #[test]
    fn rule_dispatch_does_not_allocate() {
        use BinaryOperator::*;
        let operators = [
            Plus,
            Minus,
            Divide,
            LongArrow,
            Arrow,
            StringConcat,
            Eq,
            AtArrow,
            Custom("<<=".to_string()),
        ];
        let dialects = [SqlDialect::POSTGRES, SqlDialect::MYSQL, SqlDialect::Sqlite];
        COUNTING.with(|counting| counting.set(true));
        let mut matched = 0;
        for op in &operators {
            for &dialect in &dialects {
                for rule in binary_rules(op) {
                    matched += usize::from(rule.applies(
                        dialect,
                        Server {
                            extensions: Extensions(1),
                            oldest: 0,
                        },
                        operand(Some("INT")),
                        operand(Some("JSONB")),
                    ));
                    matched += usize::from(
                        rule.parameter(
                            dialect,
                            Server {
                                extensions: Extensions(1),
                                oldest: 0,
                            },
                            false,
                            operand(Some("JSONB")),
                        )
                        .is_some(),
                    );
                }
            }
        }
        for name in ["COUNT", "SUM", "AVG", "MIN", "UNKNOWN"] {
            for rule in function_rules(name) {
                matched += usize::from(rule.applies(
                    SqlDialect::POSTGRES,
                    Server {
                        extensions: Extensions(1),
                        oldest: 0,
                    },
                    operand(Some("SMALLINT")),
                    operand(Some("TEXT")),
                    &[],
                ));
            }
        }
        COUNTING.with(|counting| counting.set(false));
        assert_eq!(ALLOCATIONS.with(Cell::get), 0);
        assert!(matched > 0);

        COUNTING.with(|counting| counting.set(true));
        drop(std::hint::black_box(vec![matched]));
        COUNTING.with(|counting| counting.set(false));
        assert_eq!(ALLOCATIONS.with(Cell::get), 1);
    }

    fn parsed(sql: &str) -> Vec<Statement> {
        Parser::parse_sql(&PostgreSqlDialect {}, sql).expect("valid SQL")
    }

    #[test]
    fn a_call_or_comparison_no_pattern_accepts_does_not_allocate() {
        let sql = "SELECT set_config('app.role', $1, true), upper(md5(name)) FROM t
            WHERE name = md5($1) AND password = $2 AND password = digest($1, 'sha256')";
        let parsed = parsed(sql);
        for statement in &parsed {
            assert_eq!(
                allocations(|| assert!(security::findings(statement).is_empty())),
                1
            );
        }
    }

    #[test]
    fn a_chain_of_comparisons_reads_its_first_value_once() {
        let time = |comparisons: usize| {
            let first = format!("md5(concat({}))", vec!["a"; 20_000].join(", "));
            let links = [" = password IS TRUE", " = password = ANY(b)"]
                .iter()
                .cycle();
            let links: String = links.take(comparisons).copied().collect();
            let sql = format!("SELECT {first}{links}");
            let parsed = parsed(&sql);
            let runs = (0..3).map(|_| {
                let start = Instant::now();
                let found = parsed.iter().flat_map(security::findings).count();
                assert_eq!(found, comparisons);
                start.elapsed()
            });
            runs.min().unwrap_or_default()
        };
        assert!(time(200) < time(1) * 20);
    }

    #[test]
    fn a_column_type_is_matched_to_its_end_without_allocating() {
        let sql = "CREATE TABLE t (a timestamp with time zone, b varchar, c pg_catalog.int8,
            d numeric(10, 2), e app.serial, f timestamp(3) without time zone, g varchar(9)[])";
        let parsed = parsed(sql);
        let Some(Statement::CreateTable(table)) = parsed.first() else {
            panic!("a table");
        };
        let mut matched = Vec::new();
        for column in &table.columns {
            let mut accepted = false;
            let run =
                || accepted = subjects::type_state(&column.data_type).matched(Conditions::MAX);
            let allocated = allocations(run);
            assert!(accepted || allocated == 0, "{column}: {allocated}");
            matched.extend(accepted.then_some(column.name.value.as_str()));
        }
        assert_eq!(matched, ["f", "g"]);
    }
}

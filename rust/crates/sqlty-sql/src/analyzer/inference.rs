use sqlparser::ast::{BinaryOperator, UnaryOperator};

use super::dialect::SqlDialect;
use super::sql_type::type_base;
use crate::catalog::Extensions;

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
}

impl RuleRef {
    /// The rule with only the documentation of `dialect` as its reference, when the rule
    /// cites it; with every citation otherwise.
    #[must_use]
    pub fn for_dialect(self, dialect: SqlDialect) -> Self {
        let cited = self.references.each.iter().find(|(d, _)| *d == dialect);
        Self {
            reference: cited.map_or(self.references.all, |(_, text)| text),
            ..self
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct References {
    pub(crate) all: &'static str,
    pub(crate) each: &'static [(SqlDialect, &'static str)],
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
        }
    }

    pub(crate) fn parameter(
        &self,
        dialect: SqlDialect,
        extensions: Extensions,
        left: bool,
        other: Option<Operand>,
    ) -> Option<&'static str> {
        let (parameter, other_types) = if left {
            (self.left_parameter, self.right)
        } else {
            (self.right_parameter, self.left)
        };
        parameter.filter(|_| self.in_dialect(dialect, extensions) && admits(other_types, other))
    }

    pub(crate) fn in_dialect(&self, dialect: SqlDialect, extensions: Extensions) -> bool {
        (self.dialects.is_empty() || self.dialects.contains(&dialect))
            && extensions.admit(self.extension)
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
        extensions: Extensions,
        left: Option<Operand>,
        right: Option<Operand>,
    ) -> bool {
        self.in_dialect(dialect, extensions) && admits(self.left, left) && admits(self.right, right)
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

    #[expect(clippy::too_many_arguments, reason = "split it, never grow it")]
    pub(crate) fn applies(
        &self,
        dialect: SqlDialect,
        extensions: Extensions,
        argument: Option<Operand>,
        second: Option<Operand>,
        all: &[Option<Operand>],
    ) -> bool {
        self.available(dialect, extensions)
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
    pub(crate) fn available(&self, dialect: SqlDialect, extensions: Extensions) -> bool {
        (self.dialects.is_empty() || self.dialects.contains(&dialect))
            && extensions.admit(self.extension)
    }
}

pub(crate) fn typed_by_rule(name: &str, dialect: SqlDialect, extensions: Extensions) -> bool {
    function_rules(name).iter().any(|rule| {
        rule.argument.is_none()
            && rule.second.is_none()
            && rule.any.is_none()
            && rule.available(dialect, extensions)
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

    use super::*;

    #[test]
    fn for_dialect_keeps_the_dialects_reference() {
        let rule = RuleRef {
            id: "test",
            reference: "PostgreSQL 17 documentation, 9.3; MySQL 8.4 Reference Manual, 14.6.1",
            reasoning: "test",
            references: References {
                all: "PostgreSQL 17 documentation, 9.3; MySQL 8.4 Reference Manual, 14.6.1",
                each: &[
                    (SqlDialect::Postgres, "PostgreSQL 17 documentation, 9.3"),
                    (SqlDialect::MySql, "MySQL 8.4 Reference Manual, 14.6.1"),
                ],
            },
        };
        let reference = |dialect| rule.for_dialect(dialect).reference;
        assert_eq!(
            reference(SqlDialect::Postgres),
            "PostgreSQL 17 documentation, 9.3"
        );
        assert_eq!(
            reference(SqlDialect::MySql),
            "MySQL 8.4 Reference Manual, 14.6.1"
        );
        assert_eq!(reference(SqlDialect::Sqlite), rule.reference);
        assert_eq!(reference(SqlDialect::Other("generic")), rule.reference);
    }

    #[test]
    fn extending_dialects_are_sqlparser_dialects() {
        for &name in EXTENDING_DIALECTS {
            assert_eq!(
                SqlDialect::from_name(name),
                SqlDialect::Other(name),
                "{name}"
            );
        }
    }

    #[test]
    fn every_rule_is_documented() {
        let binary = BINARY_RULES.iter().map(BinaryRule::explained);
        let functions = FUNCTION_RULES.iter().map(FunctionRule::explained);
        for rule in binary.chain(functions) {
            assert!(
                !rule.reference.trim().is_empty(),
                "{} has no reference",
                rule.id
            );
            assert!(
                !rule.reasoning.trim().is_empty(),
                "{} has no reasoning",
                rule.id
            );
        }
    }

    #[test]
    fn every_result_type_has_a_python_type() {
        use crate::analyzer::expr::from_sql_type;
        let binary = BINARY_RULES.iter().filter_map(|rule| match rule.result {
            RuleType::Sql(name) => Some((rule.id, rule.dialects, name)),
            _ => None,
        });
        let functions = FUNCTION_RULES.iter().filter_map(|rule| match rule.result {
            FunctionType::Sql(name) => Some((rule.id, rule.dialects, name)),
            _ => None,
        });
        for (id, dialects, name) in binary.chain(functions) {
            let dialect = dialects.first().copied().unwrap_or(SqlDialect::Postgres);
            assert!(
                name.ends_with("RANGE") || from_sql_type(name, dialect).python.is_some(),
                "{id} returns {name}, which has no Python type"
            );
        }
    }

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
        let dialects = [SqlDialect::Postgres, SqlDialect::MySql, SqlDialect::Sqlite];
        COUNTING.with(|counting| counting.set(true));
        let mut matched = 0;
        for op in &operators {
            for &dialect in &dialects {
                for rule in binary_rules(op) {
                    matched += usize::from(rule.applies(
                        dialect,
                        Extensions(1),
                        operand(Some("INT")),
                        operand(Some("JSONB")),
                    ));
                    matched += usize::from(
                        rule.parameter(dialect, Extensions(1), false, operand(Some("JSONB")))
                            .is_some(),
                    );
                }
            }
        }
        for name in ["COUNT", "SUM", "AVG", "MIN", "UNKNOWN"] {
            for rule in function_rules(name) {
                matched += usize::from(rule.applies(
                    SqlDialect::Postgres,
                    Extensions(1),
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

    #[test]
    fn operand_predicates_are_masks() {
        let jsonb = Some(type_bit("JSONB"));
        let (typed, named) = (operand(Some("app.mood")), operand(Some("JSONB")));
        assert!(admits(jsonb, named));
        assert!(!admits(jsonb, typed));
        assert!(!admits(jsonb, None));
        assert!(admits(Some(KNOWN), typed));
        assert!(!admits(Some(KNOWN), None));
        assert!(admits(None, None));
    }

    #[test]
    fn dialect_rules_come_first() {
        let first = |dialect: SqlDialect| {
            binary_rules(&BinaryOperator::LongArrow)
                .iter()
                .find(|rule| rule.applies(dialect, Extensions::default(), None, None))
                .map(|rule| rule.id)
        };
        assert_eq!(first(SqlDialect::Sqlite), Some("sqlite.json.long-arrow"));
        assert_eq!(first(SqlDialect::Postgres), Some("common.json.long-arrow"));
    }
}

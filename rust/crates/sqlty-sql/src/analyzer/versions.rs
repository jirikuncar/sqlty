use std::ops::ControlFlow;

use sqlparser::ast::{
    Expr, FunctionArgumentClause, FunctionArguments, MergeClauseKind, Spanned, Statement,
    TableFactor, Visit, Visitor,
};
use sqlparser::tokenizer::Span;

/// The server versions a database runs on, from a specifier such as `">=14,<18"`.
///
/// ```
/// use sqlty_sql::analyzer::Versions;
///
/// let versions: Versions = ">=14, <18".parse().unwrap();
/// assert_eq!(versions.to_string(), ">=14,<18");
/// assert!(versions.lacks(&[17]));
/// assert!(!versions.lacks(&[14]));
/// assert!("16".parse::<Versions>().is_err());
/// ```
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Versions {
    spec: String,
    oldest: Option<Vec<u32>>,
}

/// Why a `version` is not a specifier.
#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
#[error(
    "version must be a specifier such as \">=16\" or \">=14,<18\": clauses of >=, >, <=, <, == \
     or != and a version of dot-separated numbers, joined by commas; got {0:?}"
)]
pub struct InvalidVersions(String);

impl std::str::FromStr for Versions {
    type Err = InvalidVersions;

    fn from_str(spec: &str) -> Result<Self, InvalidVersions> {
        let invalid = || InvalidVersions(spec.to_string());
        let mut clauses = Vec::new();
        let mut oldest: Option<Vec<u32>> = None;
        for clause in spec.split(',').map(str::trim) {
            let split = clause
                .find(|c: char| c.is_ascii_digit())
                .ok_or_else(invalid)?;
            let (operator, version) = clause.split_at(split);
            let operator = operator.trim();
            if !matches!(operator, ">=" | ">" | "<=" | "<" | "==" | "!=") {
                return Err(invalid());
            }
            let mut parts = version
                .split('.')
                .map(|part| part.parse::<u32>().map_err(|_| invalid()))
                .collect::<Result<Vec<_>, _>>()?;
            while parts.len() > 1 && parts.last() == Some(&0) {
                parts.pop();
            }
            if matches!(operator, ">=" | ">" | "==") && oldest.as_ref().is_none_or(|o| parts > *o) {
                oldest = Some(parts);
            }
            clauses.push(format!("{operator}{}", version.trim()));
        }
        Ok(Self {
            spec: clauses.join(","),
            oldest,
        })
    }
}

impl std::fmt::Display for Versions {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.spec)
    }
}

impl Versions {
    /// Whether a version the specifier allows comes before `added`: without a lower bound,
    /// none does, as any version is allowed.
    pub fn lacks(&self, added: &[u32]) -> bool {
        self.oldest.as_deref().is_some_and(|oldest| oldest < added)
    }
}

pub(super) fn postgres_gaps(stmt: &Statement, versions: &Versions) -> Vec<(String, Span)> {
    let mut gates = Gates {
        versions,
        found: Vec::new(),
    };
    let _ = stmt.visit(&mut gates);
    gates.found
}

struct Gates<'a> {
    versions: &'a Versions,
    found: Vec<(String, Span)>,
}

impl Gates<'_> {
    fn gate(&mut self, what: &str, added: u32, span: Span) {
        if self.versions.lacks(&[added]) {
            self.found.push((
                format!(
                    "{what} needs PostgreSQL {added}; this database allows {}",
                    self.versions
                ),
                span,
            ));
        }
    }
}

impl Visitor for Gates<'_> {
    type Break = ();

    fn pre_visit_statement(&mut self, stmt: &Statement) -> ControlFlow<()> {
        if let Statement::Merge(merge) = stmt {
            self.gate("`MERGE`", 15, merge.merge_token.0.span);
            for clause in &merge.clauses {
                if clause.clause_kind == MergeClauseKind::NotMatchedBySource {
                    self.gate("`WHEN NOT MATCHED BY SOURCE`", 17, clause.when_token.0.span);
                }
            }
            if let Some(output) = &merge.output {
                self.gate("`MERGE ... RETURNING`", 17, output.span());
            }
        }
        ControlFlow::Continue(())
    }

    fn pre_visit_table_factor(&mut self, factor: &TableFactor) -> ControlFlow<()> {
        if let TableFactor::JsonTable { .. } = factor {
            self.gate("`JSON_TABLE`", 17, Span::empty());
        }
        ControlFlow::Continue(())
    }

    fn pre_visit_expr(&mut self, expr: &Expr) -> ControlFlow<()> {
        let Expr::Function(function) = expr else {
            return ControlFlow::Continue(());
        };
        let in_arguments = match &function.args {
            FunctionArguments::List(list) => list.clauses.iter().find_map(|clause| match clause {
                FunctionArgumentClause::IgnoreOrRespectNulls(treatment) => Some(treatment),
                _ => None,
            }),
            _ => None,
        };
        if let Some(treatment) = function.null_treatment.as_ref().or(in_arguments) {
            self.gate(&format!("`{treatment}`"), 19, function.name.span());
        }
        ControlFlow::Continue(())
    }
}

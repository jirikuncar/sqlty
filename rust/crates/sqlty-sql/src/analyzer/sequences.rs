use sqlparser::ast::{Expr, Function, FunctionArg, FunctionArgExpr, ObjectName};

use super::context::Analyzer;
use super::expr::from_sql_type;
use super::inference::{function_rules, FunctionType, Returns};
use super::names::table_key;
use super::typed::Typed;
use super::SqlDialect;

impl Analyzer<'_> {
    pub(super) fn sequence_argument(
        &self,
        function: &Function,
        args: &[FunctionArg],
    ) -> Option<*const Expr> {
        if self.dialect != SqlDialect::MARIADB {
            return None;
        }
        let position = function_rules(&self.builtin_name(&function.name))
            .iter()
            .find_map(|rule| match rule.result {
                FunctionType::Returns(Returns::Sequence(position)) => Some(position),
                _ => None,
            })?;
        match args.get(position)? {
            FunctionArg::Unnamed(FunctionArgExpr::Expr(arg)) => Some(std::ptr::from_ref(arg)),
            _ => None,
        }
    }

    pub(super) fn sequence(&self, arg: &Expr) -> Typed {
        let name = match arg {
            Expr::Identifier(ident) => ObjectName::from(vec![ident.clone()]),
            Expr::CompoundIdentifier(parts) => ObjectName::from(parts.clone()),
            _ => return Typed::UNKNOWN,
        };
        let key = table_key(&name, self.dialect);
        let value = self.schema.table(&key).and_then(|columns| {
            columns
                .iter()
                .find(|column| column.name == "next_not_cached_value")
        });
        match value {
            Some(column) => from_sql_type(&column.sql_type, self.dialect),
            None => {
                self.unknown_sequence(&key);
                Typed::UNKNOWN
            }
        }
    }
}

use std::rc::Rc;
use std::sync::Arc;

use super::sql_type::mapped;
use super::{SchemaColumn, SqlDialect};
use crate::column::{Column, Nullability};
use crate::values::{self, Value};

pub(super) type Inferred<T> = Result<T, std::convert::Infallible>;

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(super) struct Typed {
    pub(super) python: Option<Rc<str>>,
    pub(super) sql: Option<Rc<str>>,
    pub(super) values: Option<Arc<[Value]>>,
}

impl Typed {
    pub(super) const UNKNOWN: Typed = Typed {
        python: None,
        sql: None,
        values: None,
    };

    pub(super) fn new(python: Option<String>, sql: Option<String>) -> Self {
        Typed {
            python: python.map(Rc::from),
            sql: sql.map(Rc::from),
            values: None,
        }
    }

    pub(super) fn with_values(
        python: Option<String>,
        sql: Option<String>,
        values: Option<Arc<[Value]>>,
    ) -> Self {
        Typed {
            values,
            ..Typed::new(python, sql)
        }
    }

    pub(super) fn of_values(set: Vec<Value>, sql: Option<Rc<str>>) -> Option<Self> {
        let python = values::render(&set)?;
        Some(Typed {
            python: Some(Rc::from(python)),
            sql,
            values: Some(set.into()),
        })
    }

    pub(super) fn python_only(python: &str) -> Self {
        Typed {
            python: Some(Rc::from(python)),
            sql: None,
            values: None,
        }
    }

    pub(super) fn of_sql(sql: &str, dialect: SqlDialect) -> Self {
        let (python, sql) = mapped(sql, dialect);
        Typed {
            python,
            sql: Some(sql),
            values: None,
        }
    }

    pub(super) fn python(&self) -> Option<&str> {
        self.python.as_deref()
    }

    pub(super) fn sql(&self) -> Option<&str> {
        self.sql.as_deref()
    }

    pub(super) fn is_known(&self) -> bool {
        self.python.is_some()
    }

    pub(super) fn into_strings(self) -> (Option<String>, Option<String>) {
        (
            self.python.map(|ty| ty.to_string()),
            self.sql.map(|ty| ty.to_string()),
        )
    }
}

impl Column {
    pub(super) fn from_typed(name: String, typed: Typed, nullability: Nullability) -> Self {
        let values = typed.values.clone();
        let (python_type, sql_type) = typed.into_strings();
        Column {
            name,
            python_type,
            sql_type,
            nullability,
            json: None,
            values,
            null: false,
        }
    }

    pub(super) fn typed(&self) -> Typed {
        Typed::with_values(
            self.python_type.clone(),
            self.sql_type.clone(),
            self.values.clone(),
        )
    }
}

impl From<(Option<String>, Option<String>)> for Typed {
    fn from((python, sql): (Option<String>, Option<String>)) -> Self {
        Typed::new(python, sql)
    }
}

impl SchemaColumn {
    pub(super) fn typed(&self, dialect: SqlDialect) -> Typed {
        match &self.python_type {
            Some(python_type) => Typed {
                python: Some(Rc::from(python_type.as_str())),
                sql: Some(Rc::from(self.sql_type.as_str())),
                values: self.values.clone(),
            },
            None => Typed::of_sql(&self.sql_type, dialect),
        }
    }

    pub(super) fn param_typed(&self, dialect: SqlDialect) -> Typed {
        let mut typed = self.typed(dialect);
        if typed.values.is_none() {
            typed.values = self.checked.clone();
        }
        typed
    }

    pub(super) fn output_name(&self) -> String {
        let ident = self.ident.as_str();
        let unquoted =
            [('"', '"'), ('`', '`'), ('[', ']')]
                .into_iter()
                .find_map(|(open, close)| {
                    let inner = ident.strip_prefix(open)?.strip_suffix(close)?;
                    Some(inner.replace(&format!("{close}{close}"), &close.to_string()))
                });
        unquoted.unwrap_or_else(|| ident.to_string())
    }
}

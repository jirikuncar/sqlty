use std::rc::Rc;

use super::sql_type::mapped;
use super::{SchemaColumn, SqlDialect};
use crate::column::{Column, Nulls};
use crate::values::{self, Reliance, Value, ValueSet};

pub(super) type Inferred<T> = Result<T, std::convert::Infallible>;

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(super) struct Typed {
    pub(super) python: Option<Rc<str>>,
    pub(super) sql: Option<Rc<str>>,
    pub(super) values: Option<ValueSet>,
    pub(super) null: bool,
}

impl Typed {
    pub(super) const UNKNOWN: Typed = Typed {
        python: None,
        sql: None,
        values: None,
        null: false,
    };

    pub(super) const NULL: Typed = Typed {
        null: true,
        ..Typed::UNKNOWN
    };

    pub(super) fn new(python: Option<String>, sql: Option<String>) -> Self {
        Typed {
            python: python.map(Rc::from),
            sql: sql.map(Rc::from),
            ..Typed::UNKNOWN
        }
    }

    pub(super) fn with_values(
        python: Option<String>,
        sql: Option<String>,
        values: Option<ValueSet>,
    ) -> Self {
        Typed {
            values,
            ..Typed::new(python, sql)
        }
    }

    pub(super) fn of_values(
        set: Vec<Value>,
        relies: Reliance,
        sql: Option<Rc<str>>,
    ) -> Option<Self> {
        let python = values::render(&set)?;
        Some(Typed {
            python: Some(Rc::from(python)),
            sql,
            values: Some(ValueSet::new(set, relies)),
            null: false,
        })
    }

    pub(super) fn python_only(python: &str) -> Self {
        Typed {
            python: Some(Rc::from(python)),
            ..Typed::UNKNOWN
        }
    }

    pub(super) fn of_sql(sql: &str, dialect: SqlDialect) -> Self {
        let (python, sql) = mapped(sql, dialect);
        Typed {
            python,
            sql: Some(sql),
            ..Typed::UNKNOWN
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
    pub(super) fn from_typed(name: String, typed: Typed, nulls: Nulls) -> Self {
        let values = typed.values.clone();
        let untyped_null = typed.null;
        let (python_type, sql_type) = typed.into_strings();
        Column {
            name,
            python_type,
            sql_type,
            nullability: nulls.row,
            null_from: nulls.null,
            value_from: nulls.value,
            json: None,
            values,
            null: false,
            untyped_null,
        }
    }

    pub(super) fn typed(&self) -> Typed {
        Typed {
            null: self.untyped_null,
            ..Typed::with_values(
                self.python_type.clone(),
                self.sql_type.clone(),
                self.values.clone(),
            )
        }
    }

    pub(super) fn set_typed(&mut self, mut typed: Typed) {
        self.values = typed.values.take();
        self.untyped_null = typed.null;
        (self.python_type, self.sql_type) = typed.into_strings();
    }
}

impl From<(Option<String>, Option<String>)> for Typed {
    fn from((python, sql): (Option<String>, Option<String>)) -> Self {
        Typed::new(python, sql)
    }
}

impl SchemaColumn {
    pub(super) fn column(&self, dialect: SqlDialect, nulls: Nulls) -> Column {
        Column::from_typed(self.name.clone(), self.typed(dialect), nulls)
    }

    pub(super) fn typed(&self, dialect: SqlDialect) -> Typed {
        match &self.python_type {
            Some(python_type) => Typed {
                python: Some(Rc::from(python_type.as_str())),
                sql: Some(Rc::from(self.sql_type.as_str())),
                values: self.values.clone(),
                null: false,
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
}

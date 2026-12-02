use std::cell::RefCell;
use std::rc::Rc;
use std::sync::Arc;

use rustc_hash::FxHashMap;

use super::{python_type, SqlDialect};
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
        type Mapped = FxHashMap<Rc<str>, Option<Rc<str>>>;
        thread_local! {
            static MAPPED: RefCell<Vec<(SqlDialect, Mapped)>> = const { RefCell::new(Vec::new()) };
        }
        MAPPED.with_borrow_mut(|mapped| {
            let at = match mapped.iter().position(|(seen, _)| *seen == dialect) {
                Some(at) => at,
                None => {
                    mapped.push((dialect, Mapped::default()));
                    mapped.len() - 1
                }
            };
            let types = &mut mapped[at].1;
            if let Some((sql, python)) = types.get_key_value(sql) {
                return Typed {
                    python: python.clone(),
                    sql: Some(Rc::clone(sql)),
                    values: None,
                };
            }
            if types.len() >= 4096 {
                types.clear();
            }
            let python: Option<Rc<str>> = python_type(sql, dialect).map(Rc::from);
            let sql: Rc<str> = Rc::from(sql);
            types.insert(Rc::clone(&sql), python.clone());
            Typed {
                python,
                sql: Some(sql),
                values: None,
            }
        })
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

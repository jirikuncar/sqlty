use std::rc::Rc;

use super::inference::{Operand, TypeName};
use super::kind::Kind;
use super::sql_type::{union, union_members, Sql};
use super::{SchemaColumn, SqlDialect};
use crate::column::{Column, Nulls};
use crate::values::{self, ValueSet};

pub(super) type Inferred<T> = Result<T, std::convert::Infallible>;

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(super) enum Ty {
    #[default]
    Unknown,
    Null,
    Constant(Kind),
    Mixed(Rc<[Member]>),
    Sql(Sql),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum Member {
    Kind(Kind),
    Declared(Rc<str>),
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(super) enum Host {
    #[default]
    OfType,
    OfValues,
    Declared(Rc<str>),
    Hidden,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(super) struct Typed {
    pub(super) ty: Ty,
    pub(super) host: Host,
    pub(super) values: Option<ValueSet>,
}

impl Member {
    fn read(python: Rc<str>) -> Self {
        Kind::read(&python).map_or(Member::Declared(python), Member::Kind)
    }

    fn python(&self) -> String {
        match self {
            Member::Kind(kind) => kind.python().to_string(),
            Member::Declared(python) => python.to_string(),
        }
    }

    pub(super) fn is_number(&self) -> bool {
        matches!(self, Member::Kind(kind) if kind.is_number())
    }
}

impl Host {
    fn of(python: &str, ty: &Ty) -> Host {
        match ty.python() {
            Some(own) if *own == *python => Host::OfType,
            _ => Host::Declared(Rc::from(python)),
        }
    }
}

impl Ty {
    fn read(python: &str) -> Ty {
        let kind = |python: &str| match values::base(python) {
            Some("int") => Some(Kind::Integer),
            Some(_) => Some(Kind::Text),
            None => Kind::read(python),
        };
        if let Some(kind) = Kind::read(python) {
            return Ty::Constant(kind);
        }
        let kinds: Option<Vec<_>> = union_members(python).into_iter().map(kind).collect();
        match kinds.as_deref() {
            None => Ty::Unknown,
            Some([kind]) => Ty::Constant(*kind),
            Some(kinds) => Ty::Mixed(kinds.iter().copied().map(Member::Kind).collect()),
        }
    }

    fn python(&self) -> Option<Rc<str>> {
        match self {
            Ty::Unknown | Ty::Null => None,
            Ty::Constant(kind) => Some(Rc::from(kind.python())),
            Ty::Mixed(members) => Some(Rc::from(union(members.iter().map(Member::python)))),
            Ty::Sql(sql) => sql.python().cloned(),
        }
    }
}

impl Typed {
    pub(super) const UNKNOWN: Typed = Typed {
        ty: Ty::Unknown,
        host: Host::OfType,
        values: None,
    };

    pub(super) const NULL: Typed = Typed {
        ty: Ty::Null,
        ..Typed::UNKNOWN
    };

    pub(super) fn of(ty: Ty) -> Self {
        Typed {
            ty,
            ..Typed::UNKNOWN
        }
    }

    pub(super) fn constant(kind: Kind) -> Self {
        Typed::of(Ty::Constant(kind))
    }

    pub(super) fn of_sql(sql: &str, dialect: SqlDialect) -> Self {
        Typed::of(Ty::Sql(Sql::of(sql, dialect)))
    }

    pub(super) fn of_values(set: ValueSet, ty: Ty) -> Option<Self> {
        let kind = Kind::of_value(values::alike(&set)?);
        Some(Typed {
            ty: match ty {
                Ty::Sql(_) => ty,
                _ => Ty::Constant(kind),
            },
            host: Host::OfValues,
            values: Some(set),
        })
    }

    pub(super) fn declared(
        python: Option<&str>,
        sql: Option<&str>,
        values: Option<ValueSet>,
        dialect: SqlDialect,
    ) -> Self {
        let ty = match (sql, python) {
            (Some(sql), _) => Ty::Sql(Sql::of(sql, dialect)),
            (None, Some(python)) => Ty::read(python),
            (None, None) => Ty::Unknown,
        };
        let host = match python {
            Some(python) if values.is_some() && values::base(python).is_some() => Host::OfValues,
            Some(python) => Host::of(python, &ty),
            None if ty.python().is_none() => Host::OfType,
            None => Host::Hidden,
        };
        Typed { ty, host, values }
    }

    pub(super) fn stored(
        (python, sql): &(Option<String>, Option<String>),
        dialect: SqlDialect,
    ) -> Self {
        Typed::declared(python.as_deref(), sql.as_deref(), None, dialect)
    }

    pub(super) fn with_sql(self, sql: &str, dialect: SqlDialect) -> Self {
        Typed {
            ty: Ty::Sql(Sql::of(sql, dialect)),
            ..self
        }
    }

    pub(super) fn shown_as(self, python: &str) -> Self {
        Typed {
            host: Host::of(python, &self.ty),
            ..self
        }
    }

    pub(super) fn python(&self) -> Option<Rc<str>> {
        match &self.host {
            Host::OfType => self.ty.python(),
            Host::OfValues => values::render(self.values.as_deref()?).map(Rc::from),
            Host::Declared(python) => Some(Rc::clone(python)),
            Host::Hidden => None,
        }
    }

    pub(super) fn is_known(&self) -> bool {
        match (&self.host, &self.ty) {
            (Host::OfValues | Host::Declared(_), _) => true,
            (Host::Hidden, _) | (_, Ty::Unknown | Ty::Null) => false,
            (Host::OfType, Ty::Constant(_) | Ty::Mixed(_)) => true,
            (Host::OfType, Ty::Sql(sql)) => sql.python().is_some(),
        }
    }

    pub(super) fn is_declared(&self) -> bool {
        matches!(self.host, Host::Declared(_))
    }

    pub(super) fn is_null(&self) -> bool {
        self.ty == Ty::Null
    }

    pub(super) fn kind(&self) -> Option<Kind> {
        match (&self.host, &self.ty) {
            (Host::OfValues, _) => self.values.as_deref()?.first().map(Kind::of_value),
            (_, Ty::Constant(kind)) => Some(*kind),
            (Host::Declared(python), Ty::Sql(sql)) => sql.kind().or_else(|| Kind::read(python)),
            (Host::OfType, Ty::Sql(sql)) => sql.kind(),
            (Host::Hidden, Ty::Sql(_)) | (_, Ty::Unknown | Ty::Null | Ty::Mixed(_)) => None,
        }
    }

    pub(super) fn members(&self) -> Option<Rc<[Member]>> {
        if let (Host::OfType, Ty::Mixed(members)) = (&self.host, &self.ty) {
            return Some(Rc::clone(members));
        }
        let own = self.kind().filter(|_| !self.is_declared());
        let member = own.map(Member::Kind);
        Some([member.or_else(|| self.python().map(Member::read))?].into())
    }

    pub(super) fn sql_type(&self) -> Option<&Sql> {
        match &self.ty {
            Ty::Sql(sql) => Some(sql),
            _ => None,
        }
    }

    pub(super) fn sql(&self) -> Option<&str> {
        self.sql_type().map(Sql::text)
    }

    pub(super) fn name(&self) -> Option<TypeName> {
        self.sql_type().map(Sql::name)
    }

    pub(super) fn operand(&self) -> Option<Operand> {
        self.sql_type().map(Sql::operand)
    }
}

impl Column {
    pub(super) fn from_typed(name: String, typed: Typed, nulls: Nulls) -> Self {
        let mut column = Column {
            name,
            python_type: None,
            sql_type: None,
            nullability: nulls.row,
            null_from: nulls.null,
            value_from: nulls.value,
            json: None,
            values: None,
            null: false,
            untyped_null: false,
            constant: None,
        };
        column.set_typed(typed);
        column
    }

    pub(super) fn typed(&self, dialect: SqlDialect) -> Typed {
        if self.untyped_null {
            return Typed::NULL;
        }
        Typed::declared(
            self.python_type.as_deref(),
            self.sql_type.as_deref(),
            self.values.clone(),
            dialect,
        )
    }

    pub(super) fn set_typed(&mut self, typed: Typed) {
        self.python_type = typed.python().map(|python| python.to_string());
        self.sql_type = typed.sql().map(str::to_string);
        self.untyped_null = typed.is_null();
        self.constant = match typed.ty {
            Ty::Constant(kind) => kind.sql(),
            _ => None,
        };
        self.values = typed.values;
    }
}

impl SchemaColumn {
    pub(super) fn reads_not_null(&self) -> bool {
        self.not_null && !self.null_in_children
    }

    pub(super) fn column(&self, dialect: SqlDialect, nulls: Nulls) -> Column {
        Column::from_typed(self.name.clone(), self.typed(dialect), nulls)
    }

    pub(super) fn typed(&self, dialect: SqlDialect) -> Typed {
        match &self.python_type {
            None => Typed::of_sql(&self.sql_type, dialect),
            python => Typed::declared(
                python.as_deref(),
                Some(&self.sql_type),
                self.values.as_deref().cloned(),
                dialect,
            ),
        }
    }

    pub(super) fn param_typed(&self, dialect: SqlDialect) -> Typed {
        let mut typed = self.typed(dialect);
        if typed.values.is_none() {
            typed.values = self.checked.as_deref().cloned();
        }
        typed
    }
}

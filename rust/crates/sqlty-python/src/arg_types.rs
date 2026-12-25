//! The types of the values a module passes to its queries. [`ArgTypes`] is the one seam
//! between the checks that read arguments and the resolver behind them: driver calls,
//! helper calls and t-strings ask it, and [`crate::source_types::SourceTypes`] answers from the
//! module's [`Scan`] and the names it resolves. Scopes are those of the [`Scan`] the
//! checks walk, so another resolver maps them to its own.

use ruff_python_ast::Expr;

use crate::scopes::{dotted, Key, Param, Scope};

/// What a module says about the types of its values.
pub trait ArgTypes {
    /// The type `expr` has in the scopes `stack`, spelled as [`class_of`] spells a class
    /// (`int`, `uuid.UUID`, `list[int]`, `None`); `None` when the source does not say.
    fn arg_type(&self, expr: &Expr, stack: &[Scope]) -> Option<String>;

    /// Whether `expr` is a variable whose annotation excludes `None`, of a known type or not.
    fn excludes_none(&self, expr: &Expr, stack: &[Scope]) -> bool;

    /// Whether `expr` is a parameter whose default is `None`, whatever its annotation.
    fn defaults_to_none(&self, expr: &Expr, stack: &[Scope]) -> bool;

    /// Whether a comprehension or `lambda` around `expr` binds the name it starts with.
    fn hides(&self, expr: &Expr) -> bool;

    /// The class of `self`, or of a variable or `self` attribute with an evident type, spelled
    /// as the module spells it, which is how its helper methods are looked up.
    fn receiver_class(&self, receiver: &Expr, stack: &[Scope]) -> Option<String>;

    /// The class of `variable` as an argument: unlike for a receiver, a `nonlocal`
    /// binding of another class makes it unknown.
    fn variable_class(&self, variable: &Expr, stack: &[Scope]) -> Option<String>;

    /// The dotted name the name or attribute `expr` stands for through the module's imports:
    /// `psycopg.Connection` for `Connection` after `from psycopg import Connection`.
    fn qualified(&self, expr: &Expr) -> Option<String>;

    /// The texts `expr` can be: a `str` literal, a name `stack` binds once to one, or the
    /// values of a `str` enum member or of a variable typed with the enum class.
    fn arg_texts(&self, expr: &Expr, stack: &[Scope]) -> Vec<String>;

    /// The class `module.Class` the dotted `name` another checked module binds stands for,
    /// through its aliases and `NewType`s: `psycopg.Connection` for `db.Conn` after
    /// `Conn = NewType("Conn", psycopg.Connection)` in `db`.
    fn project_class(&self, name: &str) -> Option<String>;

    /// What a check compares with the placeholder `key`: the type and literal text of `expr`.
    fn param(&self, key: Key, expr: &Expr, stack: &[Scope]) -> Param {
        let items = match expr {
            Expr::Tuple(tuple) if !tuple.elts.iter().any(Expr::is_starred_expr) => Some(
                tuple
                    .elts
                    .iter()
                    .map(|item| self.arg_type(item, stack))
                    .collect(),
            ),
            _ => None,
        };
        Param {
            texts: self.arg_texts(expr, stack),
            items,
            class: self.written_class(expr, stack),
            ..self.typed_param(key, expr, stack)
        }
    }

    /// [`ArgTypes::param`] with only the type of `expr` and whether it excludes `None`.
    fn typed_param(&self, key: Key, expr: &Expr, stack: &[Scope]) -> Param {
        let known = Param::of_kind(key, self.arg_type(expr, stack));
        let typed = known.non_null || known.kind.is_none() && self.excludes_none(expr, stack);
        Param {
            non_null: typed && !self.defaults_to_none(expr, stack),
            ..known
        }
    }

    /// The class `expr` is an instance of as the module spells it: a call of the class, a
    /// variable annotated or assigned one, or `list[...]` of it for a list literal of one.
    fn written_class(&self, expr: &Expr, stack: &[Scope]) -> Option<String> {
        match expr {
            Expr::Call(call) if !self.hides(expr) => dotted(&call.func),
            Expr::Name(_) => self.variable_class(expr, stack),
            Expr::List(list) => {
                let mut classes = list.elts.iter().map(|item| self.written_class(item, stack));
                let first = classes.next()??;
                classes
                    .all(|class| class.as_deref() == Some(first.as_str()))
                    .then(|| format!("list[{first}]"))
            }
            _ => None,
        }
    }

    /// The arguments a tuple or list literal, or a dict literal of string keys, passes;
    /// `None` for anything else or a starred item, as the count of arguments is then unknown.
    fn literal_params(&self, arg: &Expr, stack: &[Scope]) -> Option<Vec<Param>> {
        let items = match arg {
            Expr::Tuple(tuple) => &tuple.elts,
            Expr::List(list) => &list.elts,
            Expr::Dict(dict) => {
                let mut found = Vec::new();
                for item in &dict.items {
                    let Some(Expr::StringLiteral(key)) = &item.key else {
                        return None;
                    };
                    found.push(self.param(
                        Key::Name(key.value.to_str().to_string()),
                        &item.value,
                        stack,
                    ));
                }
                return Some(found);
            }
            _ => return None,
        };
        if items.iter().any(|item| matches!(item, Expr::Starred(_))) {
            return None;
        }
        Some(
            items
                .iter()
                .enumerate()
                .map(|(i, item)| self.param(Key::Index(i + 1), item, stack))
                .collect(),
        )
    }
}

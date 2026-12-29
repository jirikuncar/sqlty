use std::ops::BitOr;
use std::sync::Arc;

use ruff_python_ast::{Expr, ExprStringLiteral, ExprSubscript, Operator};

use crate::index::Module;
use crate::scopes::dotted;
use crate::types::resolve::{get_name, slice_items, MAX_PARTS};
use crate::types::symbols::{Index, Source};

pub(crate) struct Overload {
    pub(crate) row: Vec<String>,
    pub(crate) annotation: Option<Expr>,
}

#[derive(Clone, Default)]
pub(crate) struct Returned {
    module: Option<Arc<Module>>,
    overloads: Arc<[Overload]>,
}

impl Returned {
    pub(crate) fn new(overloads: Vec<Overload>) -> Self {
        Returned {
            module: None,
            overloads: overloads.into(),
        }
    }

    pub(crate) fn defined_in(self, module: &Arc<Module>) -> Self {
        Returned {
            module: Some(Arc::clone(module)),
            ..self
        }
    }

    pub(crate) fn is_optional(&self, caller: &Source, index: Option<&Arc<dyn Index>>) -> bool {
        let source = match &self.module {
            Some(module) => module.source().map(|source| &**source),
            None => Some(caller),
        };
        let optional = |overload: &Overload| {
            let Some((source, annotation)) = source.zip(overload.annotation.as_ref()) else {
                return false;
            };
            let rows: Vec<Bound<'_>> = (overload.row.iter())
                .map(|name| (name.as_str(), Held::ROW))
                .collect();
            let mut reader = Reader {
                index: index.map(|index| &**index),
                left: MAX_PARTS,
            };
            reader.read(annotation, source, &rows).together
        };
        !self.overloads.is_empty() && self.overloads.iter().all(optional)
    }
}

type Bound<'a> = (&'a str, Held);

#[derive(Clone, Copy, Default)]
struct Held {
    row: bool,
    none: bool,
    together: bool,
}

impl Held {
    const ROW: Held = Held {
        row: true,
        none: false,
        together: false,
    };
    const NONE: Held = Held {
        row: false,
        none: true,
        together: false,
    };

    fn inside(self) -> Held {
        Held {
            together: self.together,
            ..Held::default()
        }
    }
}

impl BitOr for Held {
    type Output = Held;

    fn bitor(self, other: Held) -> Held {
        let (row, none) = (self.row || other.row, self.none || other.none);
        Held {
            row,
            none,
            together: self.together || other.together || row && none,
        }
    }
}

struct Reader<'i> {
    index: Option<&'i dyn Index>,
    left: usize,
}

impl Reader<'_> {
    fn spend(&mut self, parts: usize) -> bool {
        let left = self.left.checked_sub(parts);
        self.left = left.unwrap_or_default();
        left.is_some()
    }

    fn quoted(&mut self, text: &ExprStringLiteral) -> Option<Expr> {
        let text = text.value.to_str().trim();
        let parsed = (self.spend(text.len())).then(|| crate::parse::expression(text))??;
        Some(*parsed.into_syntax().body)
    }

    fn all(&mut self, items: &[Expr], source: &Source, bound: &[Bound<'_>]) -> Held {
        (items.iter().take(self.left)).fold(Held::default(), |held, item| {
            held | self.read(item, source, bound)
        })
    }

    #[recursive::recursive]
    fn read(&mut self, expr: &Expr, source: &Source, bound: &[Bound<'_>]) -> Held {
        if !self.spend(1) {
            return Held::default();
        }
        match expr {
            Expr::NoneLiteral(_) => Held::NONE,
            Expr::StringLiteral(text) => (self.quoted(text))
                .map_or_else(Held::default, |inner| self.read(&inner, source, bound)),
            Expr::BinOp(op) if op.op == Operator::BitOr => {
                self.read(&op.left, source, bound) | self.read(&op.right, source, bound)
            }
            Expr::Name(_) | Expr::Attribute(_) => self.named(expr, &[], source, bound),
            Expr::Subscript(sub) => match type_args(sub, source) {
                (Some("Optional"), items) => Held::NONE | self.all(items, source, bound),
                (Some("Union" | "Annotated" | "Literal"), items) => self.all(items, source, bound),
                (_, items) => self.named(&sub.value, items, source, bound),
            },
            _ => Held::default(),
        }
    }

    fn named(&mut self, name: &Expr, args: &[Expr], source: &Source, bound: &[Bound<'_>]) -> Held {
        let name = dotted(name).unwrap_or_default();
        if let Some((_, held)) = bound.iter().find(|(param, _)| *param == name) {
            return *held;
        }
        let args: Vec<Held> = (args.iter().take(self.left))
            .map(|arg| self.read(arg, source, bound))
            .collect();
        let alias = (source.alias(&name).map(|alias| (source, alias)))
            .or_else(|| self.index?.alias(source, &name));
        let Some((at, (params, value))) =
            alias.and_then(|(at, alias)| Some((at, at.alias_value(alias)?)))
        else {
            return (args.iter()).fold(Held::default(), |held, arg| held | arg.inside());
        };
        let params = params.unwrap_or_else(|| {
            let mut found = Vec::new();
            if !args.is_empty() {
                self.type_vars(value, at, &mut found);
            }
            found
        });
        let bound: Vec<Bound<'_>> = params.iter().map(String::as_str).zip(args).collect();
        self.read(value, at, &bound)
    }

    #[recursive::recursive]
    fn type_vars(&mut self, expr: &Expr, source: &Source, found: &mut Vec<String>) {
        if !self.spend(1) {
            return;
        }
        let items = match expr {
            Expr::Name(name) => {
                let name = name.id.as_str();
                if source.is_type_var(name) && !found.iter().any(|known| known == name) {
                    found.push(name.to_string());
                }
                return;
            }
            Expr::StringLiteral(text) => {
                if let Some(inner) = self.quoted(text) {
                    self.type_vars(&inner, source, found);
                }
                return;
            }
            Expr::BinOp(op) => {
                self.type_vars(&op.left, source, found);
                return self.type_vars(&op.right, source, found);
            }
            Expr::Subscript(sub) => type_args(sub, source).1,
            Expr::List(list) => &list.elts,
            _ => return,
        };
        for item in items.iter().take(self.left) {
            self.type_vars(item, source, found);
        }
    }
}

fn type_args<'e>(sub: &'e ExprSubscript, source: &'e Source) -> (Option<&'e str>, &'e [Expr]) {
    let items = slice_items(&sub.slice);
    let name = get_name(&sub.value).map(|name| source.aliases.get(name).map_or(name, |at| at));
    let read = match name {
        Some("Literal") => 0,
        Some("Annotated") => 1,
        _ => items.len(),
    };
    (name, items.get(..read).unwrap_or_default())
}

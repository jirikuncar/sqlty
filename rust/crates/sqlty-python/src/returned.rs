use std::ops::BitOr;
use std::sync::Arc;

use ruff_python_ast::{Expr, Operator};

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
    fn all(&mut self, items: &[Expr], source: &Source, bound: &[Bound<'_>]) -> Held {
        (items.iter()).fold(Held::default(), |held, item| {
            held | self.read(item, source, bound)
        })
    }

    #[recursive::recursive]
    fn read(&mut self, expr: &Expr, source: &Source, bound: &[Bound<'_>]) -> Held {
        let Some(left) = self.left.checked_sub(1) else {
            return Held::default();
        };
        self.left = left;
        match expr {
            Expr::NoneLiteral(_) => Held::NONE,
            Expr::StringLiteral(text) => {
                let parsed = text.value.to_str().trim();
                crate::parse::expression(parsed).map_or_else(Held::default, |parsed| {
                    self.read(&parsed.syntax().body, source, bound)
                })
            }
            Expr::BinOp(op) if op.op == Operator::BitOr => {
                self.read(&op.left, source, bound) | self.read(&op.right, source, bound)
            }
            Expr::Name(_) | Expr::Attribute(_) => self.named(expr, &[], source, bound),
            Expr::Subscript(sub) => self.subscript(&sub.value, &sub.slice, source, bound),
            _ => Held::default(),
        }
    }

    fn subscript(
        &mut self,
        value: &Expr,
        slice: &Expr,
        source: &Source,
        bound: &[Bound<'_>],
    ) -> Held {
        let items = slice_items(slice);
        let name = get_name(value).map(|name| source.aliases.get(name).map_or(name, |at| at));
        match name {
            Some("Literal") => Held::default(),
            Some("Optional") => Held::NONE | self.all(items, source, bound),
            Some("Union") => self.all(items, source, bound),
            Some("Annotated") => self.all(items.get(..1).unwrap_or_default(), source, bound),
            _ => self.named(value, items, source, bound),
        }
    }

    fn named(&mut self, name: &Expr, args: &[Expr], source: &Source, bound: &[Bound<'_>]) -> Held {
        let name = dotted(name).unwrap_or_default();
        if let Some((_, held)) = bound.iter().find(|(param, _)| *param == name) {
            return *held;
        }
        let args: Vec<Held> = (args.iter())
            .map(|arg| self.read(arg, source, bound))
            .collect();
        let inside = (args.iter()).fold(Held::default(), |held, arg| held | arg.inside());
        let alias = (source.alias(&name).map(|alias| (source, alias)))
            .or_else(|| self.index?.alias(source, &name));
        let Some((at, (params, value))) =
            alias.and_then(|(at, alias)| Some((at, at.alias_value(alias)?)))
        else {
            return inside;
        };
        let bound: Vec<Bound<'_>> = params.into_iter().zip(args).collect();
        inside | self.read(value, at, &bound)
    }
}

use foldhash::HashMap;
use std::borrow::Cow;
use std::cell::{OnceCell, RefCell};
use std::sync::Arc;

use sqlty_sql::analyzer::SchemaData;

use crate::checker::rename;
use crate::options::Options;
use crate::source_types::{resolve, spell};
use crate::types::compat::accepts;
use crate::types::symbols::{Index, ModuleTypes, NewTypes, Source};
use crate::types::ty::{NewType, Promotions, Ty};

#[derive(Default)]
pub(crate) struct Tied<'a> {
    reader: Option<Reader<'a>>,
    entries: OnceCell<Arc<NewTypes>>,
    canonical: RefCell<HashMap<String, Option<String>>>,
}

struct Reader<'a> {
    schema: &'a SchemaData,
    index: &'a Arc<dyn Index>,
    names: ModuleTypes<&'a Source>,
}

impl<'a> Tied<'a> {
    pub(crate) fn new(
        source: &'a Source,
        options: &Options<'a>,
        index: Option<&'a Arc<dyn Index>>,
        module: Option<&str>,
    ) -> Self {
        let schema = options.schema.filter(|schema| schema.types_columns());
        let reader = schema.zip(index).map(|(schema, index)| Reader {
            schema,
            index,
            names: ModuleTypes::new(
                source,
                Some(index),
                module.map(|module| module.trim_end_matches(".__init__")),
            ),
        });
        Tied {
            reader,
            ..Tied::default()
        }
    }

    fn entries(&self) -> &NewTypes {
        self.entries.get_or_init(|| {
            let reader = self.reader.as_ref();
            reader.map_or_else(Arc::default, |reader| {
                reader.index.new_types(reader.schema.type_overrides())
            })
        })
    }

    pub(crate) fn own(&self) -> Vec<(String, String)> {
        let names = self.reader.iter().map(|reader| &reader.names);
        names
            .filter_map(|names| Some((names, self.entries().defined_in(names.module())?)))
            .flat_map(|(names, defined)| {
                (defined.iter()).filter(move |(name, _)| names.is_local(name))
            })
            .flat_map(|(name, paths)| paths.iter().map(|path| (path.clone(), name.clone())))
            .collect()
    }

    pub(crate) fn canonical(&self, name: &str) -> Option<String> {
        let reader = self.reader.as_ref()?;
        if let Some(found) = self.canonical.borrow().get(name) {
            return found.clone();
        }
        let shown = |ty: &NewType| format!("{}.{}", ty.module, ty.name);
        let found = match self.entries().at(name) {
            Some(ty) => Some(shown(ty)),
            None => match resolve(&reader.names, name) {
                Some(Ty::NewType(ty)) if self.ties(&ty) => Some(shown(&ty)),
                _ => None,
            },
        };
        let mut known = self.canonical.borrow_mut();
        known.insert(name.to_string(), found.clone());
        found
    }

    fn ties(&self, ty: &NewType) -> bool {
        let defined = self.entries().defined_in(&ty.module);
        defined.is_some_and(|names| names.contains_key(&ty.name))
    }

    pub(crate) fn supertypes<'t>(&self, column: &'t str) -> Cow<'t, str> {
        if self.reader.is_none() {
            return Cow::Borrowed(column);
        }
        Cow::Owned(rename(column, |name| {
            spell(&self.entries().at(name)?.supertype)
        }))
    }

    pub(crate) fn admits(
        &self,
        field: Option<&Ty>,
        column: Option<&str>,
        promotions: Promotions,
    ) -> bool {
        let (Some(_), Some(field), Some(column)) = (&self.reader, field, column) else {
            return true;
        };
        let new_type = |member: &&Ty| matches!(member, Ty::NewType(_));
        let columns = || column.split(" | ").filter(|member| *member != "None");
        let relevant = field.members().iter().any(|member| new_type(&member))
            || columns().any(|member| self.entries().at(member).is_some());
        if column.contains('[') || !relevant {
            return true;
        }
        let takes = |member: &Ty, column: &str| {
            !member.is_none() && accepts(Some(member), Some(column), promotions)
        };
        let (tied, plain): (Vec<&Ty>, Vec<&Ty>) =
            (field.members().iter()).partition(|member| self.anchor(member).is_some());
        columns().all(|column| {
            let Some(ty) = self.entries().at(column) else {
                return tied.is_empty()
                    || column == "typing.Any"
                    || plain.iter().any(|member| takes(member, column));
            };
            let base = self.supertypes(column);
            let mut anchors = tied.iter().filter_map(|member| self.anchor(member));
            anchors.any(|anchor| chain(ty).any(|link| same(anchor, link)))
                || (plain.iter())
                    .filter(|member| !new_type(member))
                    .any(|member| takes(member, &base))
        })
    }

    fn anchor<'t>(&self, field: &'t Ty) -> Option<&'t NewType> {
        let Ty::NewType(ty) = field else { return None };
        chain(ty).find(|link| self.ties(link))
    }
}

fn chain(ty: &NewType) -> impl Iterator<Item = &NewType> {
    std::iter::successors(Some(ty), |ty| match &ty.supertype {
        Ty::NewType(link) => Some(&**link),
        _ => None,
    })
}

fn same(a: &NewType, b: &NewType) -> bool {
    a.name == b.name && a.module == b.module
}

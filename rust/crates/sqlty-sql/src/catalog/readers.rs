use std::collections::{BTreeMap, BTreeSet};

use rustc_hash::FxHashMap;
use sqlparser::ast::DataType;

use super::names::{lookup_key, type_key};
use super::resolve::element;
use super::state::{Loader, RawFunction, RawReturn, RawTable, TypeDef};
use super::Catalog;
use crate::analyzer::SqlDialect;

#[derive(Clone, PartialEq, Eq, PartialOrd, Ord)]
enum Reader {
    Relation(String),
    Function(String),
    Type,
}

#[derive(Clone, Default)]
pub(super) struct TypeReaders {
    by_name: BTreeMap<String, BTreeSet<Reader>>,
    builtin: bool,
}

fn bare(key: &str) -> &str {
    key.rsplit('.').next().unwrap_or(key)
}

impl TypeReaders {
    fn read<'t>(
        &mut self,
        types: impl IntoIterator<Item = &'t DataType>,
        dialect: SqlDialect,
        reader: &Reader,
    ) {
        for name in (types.into_iter()).filter_map(|ty| type_key(element(ty), dialect)) {
            let readers = self.by_name.entry(bare(&name).to_string()).or_default();
            readers.insert(reader.clone());
        }
    }

    pub(super) fn table(&mut self, key: &str, table: &RawTable, dialect: SqlDialect) {
        let types = table.columns.iter().map(|column| &column.ty);
        self.read(types, dialect, &Reader::Relation(key.to_string()));
    }

    pub(super) fn function(&mut self, key: &str, function: &RawFunction, dialect: SqlDialect) {
        let returned: Vec<&DataType> = match &function.returns {
            RawReturn::Rows(columns) => columns.iter().map(|(_, ty)| ty).collect(),
            RawReturn::Scalar(ty) | RawReturn::SetOf(ty) => vec![ty],
        };
        let types = function.args.iter().chain(returned);
        self.read(types, dialect, &Reader::Function(key.to_string()));
    }

    fn definition(&mut self, def: &TypeDef, dialect: SqlDialect) {
        match def {
            TypeDef::Composite(fields) => {
                self.read(fields.iter().map(|(_, ty)| ty), dialect, &Reader::Type);
            }
            TypeDef::Domain(base, ..) => self.read([base], dialect, &Reader::Type),
            TypeDef::Enum(_) | TypeDef::Unknown => {}
        }
    }
}

impl Loader {
    pub(super) fn refresh_type(&mut self, key: &str) {
        let def = self.types.get(key);
        if let Some(def) = def {
            self.readers.definition(def, self.dialect);
        }
        let name = bare(key);
        let builtin = (self.builtin).is_some_and(|known| known.readers.by_name.contains_key(name));
        self.readers.builtin |= builtin;
        let Some(mut cache) = self.cache.take() else {
            return;
        };
        let resolved = match def {
            Some(def) => self.resolve_type(key, def, &mut cache),
            None => {
                cache.types.remove(key);
                cache.composites.remove(key);
                cache.type_names.remove(key);
                true
            }
        };
        if resolved && !builtin && self.type_aliases.is_empty() {
            self.cache = Some(cache);
            self.refresh_readers(&[name.to_string()]);
        }
    }

    fn resolve_type(&self, key: &str, def: &TypeDef, cache: &mut Catalog) -> bool {
        let resolver = cache.resolver(self.dialect);
        let (mut rows, mut columns) = (FxHashMap::default(), None);
        match def {
            TypeDef::Composite(fields) => {
                rows.insert(key.to_string(), resolver.row(fields));
                columns = Some(resolver.fields(fields));
            }
            TypeDef::Domain(base, ..) if resolver.user_type(base).is_some() => return false,
            _ => {}
        }
        let Some(user) = self.resolve_user_type(key, &cache.search_path, 0, &rows) else {
            return false;
        };
        cache.composites.remove(key);
        (cache.composites).extend(columns.map(|columns| (key.to_string(), columns)));
        cache.types.insert(key.to_string(), user);
        cache.type_names.insert(key.into(), ());
        true
    }

    fn refresh_readers(&mut self, names: &[String]) {
        let readers: Vec<Reader> = (names.iter())
            .filter_map(|name| self.readers.by_name.get(name))
            .flatten()
            .cloned()
            .collect();
        for reader in readers {
            match reader {
                Reader::Relation(key) => self.refresh_relation(key),
                Reader::Function(key) => self.refresh_function(key),
                Reader::Type => self.cache = None,
            }
        }
    }

    pub(super) fn set_search_path(&mut self, path: Vec<String>) {
        let before = std::mem::replace(&mut self.search_path, path);
        let Some(cache) = self.cache.as_mut() else {
            return;
        };
        cache.search_path.clone_from(&self.search_path);
        let paths = [&before, &self.search_path];
        let listed = |path: &&Vec<String>| path.iter().any(|schema| schema == "pg_catalog");
        let aliased = self.readers.builtin || !self.type_aliases.is_empty();
        if aliased || paths.iter().any(listed) {
            self.cache = None;
            return;
        }
        let moved = |find: &dyn Fn(&[String]) -> Option<String>| find(paths[0]) != find(paths[1]);
        let types: Vec<String> = (self.readers.by_name.keys())
            .filter(|name| moved(&|path| lookup_key(&self.types, path, name).map(str::to_string)))
            .cloned()
            .collect();
        let functions: Vec<String> = (self.returned_by.iter())
            .filter(|(name, _)| {
                moved(&|path| lookup_key(&self.relations, path, name).map(str::to_string))
            })
            .flat_map(|(_, functions)| functions.iter().cloned())
            .collect();
        self.refresh_readers(&types);
        for key in functions {
            self.refresh_function(key);
        }
    }
}

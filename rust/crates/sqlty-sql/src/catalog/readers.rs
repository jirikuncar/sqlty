use std::collections::{BTreeMap, BTreeSet};

use rustc_hash::FxHashMap;
use sqlparser::ast::DataType;

use super::names::{lookup_key, type_key};
use super::resolve::element;
use super::state::{Loader, RawFunction, RawReturn, RawTable, TypeDef};
use super::Catalog;
use crate::analyzer::SqlDialect;

#[derive(Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub(super) enum Reader {
    Relation(String),
    Function(String),
    Type(String),
}

#[derive(Clone, Default)]
pub(super) struct TypeReaders {
    by_name: BTreeMap<String, BTreeSet<Reader>>,
    names: FxHashMap<Reader, BTreeSet<String>>,
    builtin: bool,
}

#[derive(Clone, Default)]
pub(super) struct StaleType {
    unresolved: BTreeSet<String>,
    refreshed: BTreeSet<Reader>,
}

impl Reader {
    fn type_name(&self) -> Option<&str> {
        match self {
            Reader::Type(name) => Some(name),
            Reader::Relation(_) | Reader::Function(_) => None,
        }
    }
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
        let found = (types.into_iter()).filter_map(|ty| type_key(element(ty), dialect));
        let mut found = found.peekable();
        if found.peek().is_none() {
            return;
        }
        let names = self.names.entry(reader.clone()).or_default();
        for name in found.filter(|name| names.insert(name.clone())) {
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

    fn definition(&mut self, key: &str, def: &TypeDef, dialect: SqlDialect) {
        let reader = Reader::Type(bare(key).to_string());
        match def {
            TypeDef::Composite(fields) => {
                self.read(fields.iter().map(|(_, ty)| ty), dialect, &reader);
            }
            TypeDef::Domain(base, ..) => self.read([base], dialect, &reader),
            TypeDef::Enum(_) | TypeDef::Unknown => {}
        }
    }
}

impl Loader {
    pub(super) fn refresh_type(&mut self, key: &str) {
        let def = self.types.get(key);
        if let Some(def) = def {
            self.readers.definition(key, def, self.dialect);
        }
        let name = bare(key);
        let builtin = (self.builtin).is_some_and(|known| known.readers.by_name.contains_key(name));
        self.readers.builtin |= builtin;
        let known = (self.cache.as_ref()).is_some_and(|cache| cache.types.contains_key(key));
        let plain = known && !builtin && self.type_aliases.is_empty();
        if plain && matches!(def, Some(TypeDef::Enum(_))) {
            let (name, key) = (name.to_string(), key.to_string());
            if !self.stale_types.contains_key(&name) {
                self.outdate_readers_of(&name);
            }
            let stale = self.stale_types.entry(name.clone()).or_default();
            stale.unresolved.insert(key);
            for reader in std::mem::take(&mut stale.refreshed) {
                (self.outdated.entry(reader).or_default()).insert(name.clone());
            }
            return;
        }
        if !self.stale_types.is_empty()
            && !self.staled_by(&Reader::Type(name.to_string())).is_empty()
        {
            self.refresh_stale_types();
        }
        let def = self.types.get(key);
        let Some(mut cache) = self.cache.take() else {
            return;
        };
        let resolved = match def {
            Some(def) => self.resolve_type(key, def, &mut cache),
            None => {
                cache.types.remove(key);
                cache.composites.remove(key);
                cache.type_names.remove(key);
                Some(())
            }
        };
        if resolved.is_some() && !builtin && self.type_aliases.is_empty() {
            self.cache = Some(cache);
            self.refresh_readers(&[name.to_string()]);
        }
    }

    fn resolve_type(&self, key: &str, def: &TypeDef, cache: &mut Catalog) -> Option<()> {
        let resolver = cache.resolver(self.dialect);
        let (mut rows, mut columns) = (FxHashMap::default(), None);
        match def {
            TypeDef::Composite(fields) => {
                rows.insert(key.to_string(), resolver.row(fields));
                columns = Some(resolver.fields(fields));
            }
            TypeDef::Domain(base, ..) if resolver.user_type(base).is_some() => return None,
            _ => {}
        }
        let user = self.resolve_user_type(key, &cache.search_path, 0, &rows)?;
        cache.composites.remove(key);
        (cache.composites).extend(columns.map(|columns| (key.to_string(), columns)));
        cache.types.insert(key.to_string(), user);
        cache.type_names.insert(key.into(), ());
        Some(())
    }

    fn names_of(&self, reader: &Reader) -> Vec<String> {
        let names = self.readers.names.get(reader);
        names.into_iter().flatten().cloned().collect()
    }

    fn staled_by(&self, reader: &Reader) -> BTreeSet<String> {
        let mut stale = BTreeSet::new();
        for name in self.readers.names.get(reader).into_iter().flatten() {
            let direct = self.stale_types.get_key_value(bare(name));
            stale.extend(direct.map(|(name, _)| name.clone()));
            let nested = self.outdated.get(&Reader::Type(bare(name).to_string()));
            stale.extend(nested.into_iter().flatten().cloned());
        }
        stale
    }

    pub(super) fn outdate(&mut self, reader: Reader) {
        if !self.stale_types.is_empty() {
            let stale = self.staled_by(&reader);
            self.outdated
                .extend(Some((reader, stale)).filter(|(_, stale)| !stale.is_empty()));
        }
    }

    fn outdate_readers_of(&mut self, stale: &str) {
        let mut left = vec![stale.to_string()];
        while let Some(name) = left.pop() {
            for reader in self.readers.by_name.get(&name).into_iter().flatten() {
                let outdated = self.outdated.entry(reader.clone()).or_default();
                let unseen = outdated.insert(stale.to_string());
                left.extend(reader.type_name().filter(|_| unseen).map(str::to_string));
            }
        }
    }

    pub(super) fn refresh_stale_types(&mut self) {
        self.outdated.clear();
        for (name, stale) in std::mem::take(&mut self.stale_types) {
            self.resolve_enums(&stale.unresolved);
            let readers = self.readers.by_name.get(&name).into_iter().flatten();
            let outdated = readers.filter(|reader| !stale.refreshed.contains(reader));
            self.refresh(outdated.cloned().collect());
        }
    }

    pub(super) fn refresh_read(&mut self, reads: Vec<Reader>) -> bool {
        let reads: BTreeSet<Reader> = reads.into_iter().collect();
        reads.iter().fold(false, |changed, reader| {
            let refreshed = match reader {
                Reader::Type(key) => {
                    let name = bare(key);
                    self.refresh_enum(name) | self.refresh_reader(&Reader::Type(name.to_string()))
                }
                Reader::Relation(_) => self.refresh_reader(reader),
                Reader::Function(_) => self.refresh_rows_of(reader) | self.refresh_reader(reader),
            };
            changed | refreshed
        })
    }

    fn refresh_rows_of(&mut self, function: &Reader) -> bool {
        self.names_of(function).iter().fold(false, |changed, name| {
            let rows = lookup_key(&self.relations, &self.search_path, name);
            let rows = rows.map(|key| Reader::Relation(key.to_string()));
            changed | rows.is_some_and(|rows| self.refresh_reader(&rows))
        })
    }

    fn refresh_reader(&mut self, reader: &Reader) -> bool {
        let Some(stale) = self.outdated.remove(reader) else {
            return false;
        };
        let nested = |name: &String| {
            let mut readers = self.readers.by_name.get(name).into_iter().flatten();
            readers.any(|reader| reader.type_name().is_some())
        };
        if stale.iter().any(nested) {
            self.refresh_stale_types();
            return true;
        }
        for name in &stale {
            self.refresh_enum(name);
            let stale = self.stale_types.get_mut(name).into_iter();
            stale.for_each(|stale| stale.refreshed.extend([reader.clone()]));
        }
        self.refresh(vec![reader.clone()]);
        true
    }

    fn refresh_enum(&mut self, name: &str) -> bool {
        let stale = self.stale_types.get_mut(name);
        let unresolved = stale.map(|stale| std::mem::take(&mut stale.unresolved));
        let unresolved = unresolved.unwrap_or_default();
        self.resolve_enums(&unresolved);
        !unresolved.is_empty()
    }

    fn resolve_enums(&mut self, keys: &BTreeSet<String>) {
        let mut cache = self.cache.take();
        for (key, def) in keys.iter().filter_map(|key| self.types.get_key_value(key)) {
            cache.iter_mut().for_each(|cache| {
                self.resolve_type(key, def, cache);
            });
        }
        self.cache = cache;
    }

    fn refresh_readers(&mut self, names: &[String]) {
        let readers: Vec<Reader> = (names.iter())
            .filter_map(|name| self.readers.by_name.get(name))
            .flatten()
            .cloned()
            .collect();
        self.refresh(readers);
    }

    fn refresh(&mut self, readers: Vec<Reader>) {
        for reader in readers {
            match reader {
                Reader::Relation(key) => self.refresh_relation(key),
                Reader::Function(key) => self.refresh_function(key),
                Reader::Type(_) => self.cache = None,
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

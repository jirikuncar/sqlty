use std::collections::BTreeSet;
use std::ops::{self, ControlFlow};
use std::sync::Arc;

use rustc_hash::FxHashMap;
use sqlparser::ast;
use sqlty_rules::Rule;

use crate::analyzer::{judge_view, Carried, SqlDialect, TenantView};
use crate::finding::Finding;

use super::names::{lookup_key, name_key};
use super::read::view_at;
use super::state::Loader;
use super::{Catalog, Relation};

#[derive(Clone, Default)]
pub(crate) struct TenantViews {
    carried: FxHashMap<Arc<str>, Carried>,
    findings: Vec<Finding>,
}

struct Defined {
    key: Arc<str>,
    at: ops::Range<usize>,
    path: Arc<Vec<String>>,
    view: ast::CreateView,
}

impl Catalog {
    pub(crate) fn tenant_view(&self, name: &str) -> Option<&Carried> {
        let views = &self.tenant_views.carried;
        if views.is_empty() {
            return None;
        }
        let key = lookup_key(&self.relations, &self.search_path, self.norm(name))?;
        views.get(key)
    }

    /// The views that read a tenant table of every tenant and leave no query a way to pin
    /// its key: `tenant-scope` findings at each `CREATE VIEW`, sorted by position.
    pub fn tenant_views(&self) -> &[Finding] {
        &self.tenant_views.findings
    }

    pub(super) fn judge_views(&mut self, loader: &Loader, schema_sql: &str) {
        if loader.views.is_empty() || !self.has_tenancy() {
            return;
        }
        let views = self.defined_views(loader, schema_sql);
        let own_path = self.search_path.clone();
        for defined in self.reading_order(&views, loader.dialect) {
            self.search_path.clone_from(&defined.path);
            let TenantView { carried, unpinned } = judge_view(self, loader.dialect, &defined.view);
            if let Some(carried) = carried {
                let key = Arc::clone(&defined.key);
                self.tenant_views.carried.insert(key, carried);
            }
            let found = unpinned.into_iter().map(|message| Finding {
                rule: Rule::TenantScope,
                message,
                span: defined.at.clone(),
                fix: Vec::new(),
            });
            self.tenant_views.findings.extend(found);
        }
        self.search_path = own_path;
        let start = |finding: &Finding| finding.span.start;
        self.tenant_views.findings.sort_by_key(start);
    }

    fn defined_views(&self, loader: &Loader, schema_sql: &str) -> Vec<Defined> {
        let known = |key: &&Arc<str>| matches!(self.relations.get(*key), Some(Relation::View(_)));
        let mut views: Vec<Defined> = (self.index.relations.by_key.iter())
            .filter(known)
            .filter_map(|key| {
                let loaded = loader.views.get(&**key)?;
                let at = loader.defined.get(&**key)?.at.clone();
                let text = schema_sql.get(at.clone())?;
                Some(Defined {
                    key: Arc::clone(key),
                    view: view_at(text, loader.dialect)?,
                    path: Arc::clone(&loaded.path),
                    at,
                })
            })
            .collect();
        views.sort_by_key(|view| view.at.start);
        views
    }

    fn reading_order<'v>(&self, views: &'v [Defined], dialect: SqlDialect) -> Vec<&'v Defined> {
        let by_key: FxHashMap<&str, &Defined> =
            views.iter().map(|view| (&*view.key, view)).collect();
        let mut order = Vec::new();
        let mut met = BTreeSet::new();
        let mut stack: Vec<(&Defined, bool)> = views.iter().rev().map(|v| (v, false)).collect();
        while let Some((view, sources_done)) = stack.pop() {
            if sources_done {
                order.push(view);
                continue;
            }
            if !met.insert(&*view.key) {
                continue;
            }
            stack.push((view, true));
            let _ = ast::visit_relations(&view.view.query, |name| {
                let name = name_key(name, dialect);
                let key = lookup_key(&self.relations, &view.path, self.norm(&name));
                let source = key.and_then(|key| by_key.get(key));
                stack.extend(source.map(|source| (*source, false)));
                ControlFlow::<()>::Continue(())
            });
        }
        order
    }
}

use ruff_python_ast::name::Name;
use ruff_python_ast::{Alias, ExceptHandler, Stmt, StmtImport, StmtImportFrom};

use crate::frozen::{Frozen, Table};

/// The modules `typing` names are imported from.
pub const TYPING_MODULES: [&str; 2] = ["typing", "typing_extensions"];

/// `import original as local`, or `from module import original as local`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Import {
    /// The name bound: `asname`, else the name as spelled (`a.b` for `import a.b`).
    pub local: Name,
    /// The name imported.
    pub original: Name,
    /// The module of a `from` import, without its leading dots; `None` for `import`.
    pub module: Option<Name>,
    /// The number of leading dots.
    pub level: u32,
}

/// The imports of a module, which decide what its names refer to.
pub struct Imports {
    /// Every alias, in `ast.walk` order.
    pub entries: Vec<Import>,
    /// Absolute imports, local name to dotted name (`D` to `decimal.Decimal`); the first
    /// binding wins.
    pub imported: Table,
    /// `(local, original)` names of `typing` and its members, a later pair wins.
    pub typing: Vec<(Name, Name)>,
}

impl Imports {
    /// The imports of `body`, at any depth.
    pub fn of(body: &[Stmt]) -> Self {
        let mut imports = Vec::new();
        collect_imports(body, 1, &mut imports);
        imports.sort_by_key(|(depth, _)| *depth);
        let aliases = imports.iter().map(|(_, stmt)| stmt.names().len()).sum();
        let mut entries = Vec::with_capacity(aliases);
        let mut imported = Vec::with_capacity(aliases);
        let mut typing = Vec::new();
        for (_, stmt) in &imports {
            let from = stmt.module();
            for alias in stmt.names() {
                let original = &alias.name.id;
                let local = alias.asname.as_ref().map_or(original, |asname| &asname.id);
                if TYPING_MODULES.contains(&from.as_ref().unwrap_or(original).as_str()) {
                    typing.push((local.clone(), original.clone()));
                }
                match &from {
                    Some(module) if stmt.level() == 0 && !module.is_empty() => {
                        imported.push((local.clone(), dotted(module, original)));
                    }
                    Some(_) => {}
                    None if alias.asname.is_some() => {
                        imported.push((local.clone(), original.clone()));
                    }
                    None => {
                        let root = original
                            .split_once('.')
                            .map_or_else(|| original.clone(), |(root, _)| Name::new(root));
                        imported.push((root.clone(), root));
                    }
                }
                entries.push(Import {
                    local: local.clone(),
                    original: original.clone(),
                    module: from.clone(),
                    level: stmt.level(),
                });
            }
        }
        Self {
            entries,
            imported: imported.into_iter().rev().collect(),
            typing,
        }
    }
}

fn dotted(module: &str, name: &str) -> Name {
    Name::join(&[module, name], ".")
}

enum ImportStmt<'a> {
    From(&'a StmtImportFrom),
    Plain(&'a StmtImport),
}

impl ImportStmt<'_> {
    fn names(&self) -> &[Alias] {
        match self {
            Self::From(node) => &node.names,
            Self::Plain(node) => &node.names,
        }
    }

    fn module(&self) -> Option<Name> {
        match self {
            Self::From(node) => Some(
                node.module
                    .as_ref()
                    .map_or_else(Name::empty, |m| m.id.clone()),
            ),
            Self::Plain(_) => None,
        }
    }

    fn level(&self) -> u32 {
        match self {
            Self::From(node) => node.level,
            Self::Plain(_) => 0,
        }
    }
}

fn collect_imports<'a>(body: &'a [Stmt], depth: usize, out: &mut Vec<(usize, ImportStmt<'a>)>) {
    for stmt in body {
        match stmt {
            Stmt::Import(node) => out.push((depth, ImportStmt::Plain(node))),
            Stmt::ImportFrom(node) => out.push((depth, ImportStmt::From(node))),
            Stmt::FunctionDef(node) => collect_imports(&node.body, depth + 1, out),
            Stmt::ClassDef(node) => collect_imports(&node.body, depth + 1, out),
            Stmt::With(node) => collect_imports(&node.body, depth + 1, out),
            Stmt::For(node) => {
                collect_imports(&node.body, depth + 1, out);
                collect_imports(&node.orelse, depth + 1, out);
            }
            Stmt::While(node) => {
                collect_imports(&node.body, depth + 1, out);
                collect_imports(&node.orelse, depth + 1, out);
            }
            Stmt::If(node) => {
                collect_imports(&node.body, depth + 1, out);
                for (index, clause) in node.elif_else_clauses.iter().enumerate() {
                    let nested = depth + 1 + index + usize::from(clause.test.is_some());
                    collect_imports(&clause.body, nested, out);
                }
            }
            Stmt::Try(node) => {
                collect_imports(&node.body, depth + 1, out);
                for ExceptHandler::ExceptHandler(handler) in &node.handlers {
                    collect_imports(&handler.body, depth + 2, out);
                }
                collect_imports(&node.orelse, depth + 1, out);
                collect_imports(&node.finalbody, depth + 1, out);
            }
            Stmt::Match(node) => {
                for case in &node.cases {
                    collect_imports(&case.body, depth + 2, out);
                }
            }
            _ => {}
        }
    }
}

/// Local names bound to imported names `(module, name)`.
pub type Functions = Frozen<(Name, Name)>;
/// What `imports_of` gives: the functions, and the modules by local name.
pub type Targets = (Functions, Table);

/// The local names `entries` bind to imported functions `(module, name)` and to modules,
/// which tell what a call of the module `module` reaches in another; relative imports are
/// left out when `module` is `None`.
pub fn imports_of(entries: &[Import], module: Option<&str>) -> Targets {
    let mut functions = Vec::with_capacity(entries.len());
    let mut modules = Vec::with_capacity(entries.len());
    for import in entries {
        let Some(written) = &import.module else {
            modules.push((import.local.clone(), import.original.clone()));
            continue;
        };
        let Some(base) = absolute(written, import.level, module) else {
            continue;
        };
        let target = if base.is_empty() {
            import.original.clone()
        } else {
            dotted(&base, &import.original)
        };
        modules.push((import.local.clone(), target));
        functions.push((import.local.clone(), (base, import.original.clone())));
    }
    (
        functions.into_iter().collect(),
        modules.into_iter().collect(),
    )
}

fn absolute(written: &Name, level: u32, module: Option<&str>) -> Option<Name> {
    if level == 0 {
        return Some(written.clone());
    }
    let mut package = module?;
    for _ in 1..level {
        package = parent(package)?;
    }
    let package = parent(package).unwrap_or_default();
    Some(match (package, written.as_str()) {
        ("", _) => written.clone(),
        (_, "") => Name::new(package),
        _ => dotted(package, written),
    })
}

fn parent(module: &str) -> Option<&str> {
    module.rsplit_once('.').map(|(parent, _)| parent)
}

/// The module a dotted prefix names, through the modules `modules` binds.
pub fn module_of(prefix: &str, modules: &Table) -> String {
    let (head, rest) = prefix.split_once('.').unwrap_or((prefix, ""));
    match modules.get(head) {
        Some(module) if rest.is_empty() => module.to_string(),
        Some(module) => format!("{module}.{rest}"),
        None => prefix.to_string(),
    }
}

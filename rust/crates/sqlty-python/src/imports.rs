use foldhash::{HashMap, HashMapExt};

use ruff_python_ast::{ExceptHandler, Stmt, StmtImport, StmtImportFrom};

use crate::frozen::{Frozen, Table};

/// The modules `typing` names are imported from.
pub const TYPING_MODULES: [&str; 2] = ["typing", "typing_extensions"];

/// `import original as local`, or `from module import original as local`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Import {
    /// The name bound: `asname`, else the name as spelled (`a.b` for `import a.b`).
    pub local: String,
    /// The name imported.
    pub original: String,
    /// The module of a `from` import, without its leading dots; `None` for `import`.
    pub module: Option<String>,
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
    pub typing: Vec<(String, String)>,
}

impl Imports {
    /// The imports of `body`, at any depth.
    pub fn of(body: &[Stmt]) -> Self {
        let mut imports = Vec::new();
        collect_imports(body, 1, &mut imports);
        imports.sort_by_key(|(depth, _)| *depth);
        let mut imported = HashMap::new();
        let mut found = Self {
            entries: Vec::new(),
            imported: Table::default(),
            typing: Vec::new(),
        };
        for (_, stmt) in &imports {
            match stmt {
                ImportStmt::From(from) => {
                    let module_name = from.module.as_ref().map_or("", |m| m.as_str());
                    let is_typing = TYPING_MODULES.contains(&module_name);
                    for alias in &from.names {
                        let local = alias.asname.as_ref().unwrap_or(&alias.name).to_string();
                        let original = alias.name.to_string();
                        if is_typing {
                            found.typing.push((local.clone(), original.clone()));
                        }
                        if from.level == 0 && !module_name.is_empty() {
                            imported
                                .entry(local.clone())
                                .or_insert_with(|| format!("{module_name}.{original}"));
                        }
                        found.entries.push(Import {
                            local,
                            original,
                            module: Some(module_name.to_string()),
                            level: from.level,
                        });
                    }
                }
                ImportStmt::Plain(import) => {
                    for alias in &import.names {
                        let name = alias.name.as_str();
                        if TYPING_MODULES.contains(&name) {
                            let local = alias.asname.as_ref().unwrap_or(&alias.name).to_string();
                            found.typing.push((local, name.to_string()));
                        }
                        let root = name.split('.').next().unwrap_or(name);
                        let (local, dotted) = match &alias.asname {
                            Some(asname) => (asname.as_str(), name),
                            None => (root, root),
                        };
                        imported
                            .entry(local.to_string())
                            .or_insert_with(|| dotted.to_string());
                        found.entries.push(Import {
                            local: alias.asname.as_ref().unwrap_or(&alias.name).to_string(),
                            original: name.to_string(),
                            module: None,
                            level: 0,
                        });
                    }
                }
            }
        }
        found.imported = imported.into();
        found
    }
}

enum ImportStmt<'a> {
    From(&'a StmtImportFrom),
    Plain(&'a StmtImport),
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
pub type Functions = Frozen<(String, String)>;
/// What `imports_of` gives: the functions, and the modules by local name.
pub type Targets = (Functions, Table);

/// The local names `entries` bind to imported functions `(module, name)` and to modules,
/// which tell what a call of the module `module` reaches in another; relative imports are
/// left out when `module` is `None`.
pub fn imports_of(entries: &[Import], module: Option<&str>) -> Targets {
    let mut functions = Vec::new();
    let mut modules = Vec::new();
    let package = module.map_or("", |module| {
        module.rsplit_once('.').map_or("", |(package, _)| package)
    });
    for import in entries {
        let Some(base) = &import.module else {
            modules.push((import.local.clone(), import.original.clone()));
            continue;
        };
        let mut base = base.clone();
        if import.level != 0 {
            if module.is_none() {
                continue;
            }
            let parts: Vec<&str> = if package.is_empty() {
                Vec::new()
            } else {
                package.split('.').collect()
            };
            let up = import.level as usize - 1;
            if up > parts.len() {
                continue;
            }
            let mut parts: Vec<&str> = parts[..parts.len() - up].to_vec();
            if !base.is_empty() {
                parts.push(&base);
            }
            base = parts.join(".");
        }
        modules.push((
            import.local.clone(),
            if base.is_empty() {
                import.original.clone()
            } else {
                format!("{base}.{}", import.original)
            },
        ));
        functions.push((import.local.clone(), (base, import.original.clone())));
    }
    (
        functions.into_iter().collect(),
        modules.into_iter().collect(),
    )
}

/// The module a dotted prefix names, through the modules `modules` binds.
pub fn module_of(prefix: &str, modules: &Table) -> String {
    let (head, rest) = prefix.split_once('.').unwrap_or((prefix, ""));
    match modules.get(head) {
        Some(module) if rest.is_empty() => module.clone(),
        Some(module) => format!("{module}.{rest}"),
        None => prefix.to_string(),
    }
}

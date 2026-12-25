use crate::common::*;
use sqlty_python::index::*;
use sqlty_python::types::info::Dict;

#[test]
fn a_module_without_a_name_has_no_relative_imports() {
    let source = Source::new(
        "from . import a\nfrom .b import c\nfrom d import e\n",
        (3, 14),
    )
    .unwrap();
    let (functions, modules) = imports_of(&source.entries, None);
    assert_eq!(functions.keys().collect::<Vec<_>>(), ["e"]);
    assert_eq!(modules.keys().collect::<Vec<_>>(), ["e"]);
}

#[test]
fn a_source_imports_relative_to_the_module_it_is_read_as() {
    let source = Source::new("from .b import c\n", (3, 14))
        .unwrap()
        .named(Some("app.a"));
    let own = source.targets_in(None);
    let other = source.targets_in(Some("lib.a"));
    assert_eq!(
        own.0.get("c").map(|(module, _)| module.as_str()),
        Some("app.b")
    );
    assert_eq!(
        other.0.get("c").map(|(module, _)| module.as_str()),
        Some("lib.b")
    );
}

#[test]
fn a_module_is_renamed_for_an_importer_of_another_folder() {
    let module = |name: &str| Arc::new(Module::new(Arc::from("x = 1\n"), name, (3, 14)));
    let rows = module("rows");
    assert_eq!(rows.renamed("lib.rows").name(), "lib.rows");
    assert!(Arc::ptr_eq(&rows.renamed("rows"), &rows));
    let package = module("lib.__init__");
    assert_eq!(package.renamed("tools.lib").name(), "tools.lib.__init__");
    assert!(Arc::ptr_eq(&package.renamed("lib"), &package));
}

#[test]
fn a_top_level_module_imports_relative_to_the_root() {
    let source = Source::new(
        "from . import a\nfrom .. import b\nfrom .c import d\n",
        (3, 14),
    )
    .unwrap();
    let (_, modules) = imports_of(&source.entries, Some("app"));
    let modules: Vec<_> = modules.iter().collect();
    assert_eq!(
        modules,
        [(&"a".into(), &"a".into()), (&"d".into(), &"c.d".into())]
    );
}

#[test]
fn a_module_keeps_its_tree_once_a_lookup_parses_it() {
    let module = Module::new(Arc::from("x = 1\n"), "app.a", (3, 14));
    let loaded = module.load().unwrap();
    assert_eq!(loaded.module.as_deref(), Some("app.a"));
    let kept = Arc::clone(module.source().unwrap());
    assert!(!Arc::ptr_eq(&loaded, &kept));
    assert!(Arc::ptr_eq(&module.load().unwrap(), &kept));
}

#[test]
fn a_fork_takes_the_sources_it_was_built_with() {
    let a = Arc::new(Module::new(Arc::from("x = 1\n"), "a", (3, 14)));
    let mut builder = Builder::new((3, 14));
    builder.add_found("a", a, &Dict::new());
    let mut fork = builder.build().fork();
    let b = Arc::new(Module::parsed(Arc::new(
        Source::new("y = 1\n", (3, 14)).unwrap().named(Some("b")),
    )));
    assert!(!fork.add_found("b", b, &Dict::new()));
    let index = fork.build();
    assert!(index.source("a").is_some() && index.source("b").is_some());
}

#[test]
fn a_replaced_module_is_read_from_its_new_source() {
    let a = Arc::new(Module::new(Arc::from("x = 1\n"), "a", (3, 14)));
    let mut builder = Builder::new((3, 14));
    builder.add_found("a", a, &Dict::new());
    builder.add_found(
        "b",
        Arc::new(Module::new(Arc::from("y = 1\n"), "b", (3, 14))),
        &Dict::new(),
    );
    let index = builder.build();
    let edited = Arc::new(Module::new(Arc::from("x = 2\n"), "a", (3, 14)));
    let replaced = index.replaced(&["a".to_string()], &edited);
    assert!(Arc::ptr_eq(replaced.module("a").unwrap(), &edited));
    assert!(Arc::ptr_eq(
        replaced.module("b").unwrap(),
        index.module("b").unwrap()
    ));
    assert_eq!(replaced.version(), index.version());
}

#[test]
fn a_module_is_read_as_its_name_and_version() {
    let module = Module::new(Arc::from("x = 1\n"), "app.a", (3, 13));
    assert_eq!((module.name(), module.version()), ("app.a", (3, 13)));
}

fn cyclic() -> Arc<HelperIndex> {
    let mut builder = Builder::new((3, 14));
    for (name, other) in [("a", "b"), ("b", "a")] {
        let text =
            format!("from {other} import x, C, R\nfrom {name} import S\nclass S(R):\n    pass\n");
        builder.add_found(
            name,
            Arc::new(Module::new(Arc::from(text), name, (3, 14))),
            &Dict::new(),
        );
    }
    builder.build()
}

#[test]
fn names_two_modules_import_from_each_other_resolve_to_nothing() {
    let index = cyclic();
    assert!(index.get("a", "x").is_none() && index.get("a", "C.m").is_none());
    let types = index.types();
    let source = Source::new("from a import x, R\nfrom nope import y\n", (3, 14))
        .unwrap()
        .named(Some("m"));
    assert!(types.type_of(&source, "x").is_none());
    assert!(types.type_of(&source, "y").is_none());
    assert!(types.type_alias(&source, "x").is_none());
    assert!(types.row_type(&source, "R").is_none());
    assert!(types.row_type(&source, "S").is_none());
    let mut forked = index.fork();
    let roots = Roots {
        paths: &[],
        read: &|_| None,
    };
    forked.register("a.x", "query", None, roots, None);
    assert_eq!(
        forked
            .build()
            .get("a", "x")
            .map(|helper| helper.query.as_str()),
        Some("query")
    );
}

#[test]
fn a_registered_helper_is_read_from_the_first_root_holding_its_module() {
    let read = |path: &Path| match path.to_str()? {
        "/two/pkg/mod/__init__.py" => Some("\u{feff}def run(query, row):\n    pass\n".to_string()),
        "/two/bad/__init__.py" => Some("def (".to_string()),
        _ => None,
    };
    let paths = [PathBuf::from("/one"), PathBuf::from("/two")];
    let mut builder = Builder::new((3, 14));
    for import_path in ["pkg.mod.run", "pkg.mod.run", "bad.run"] {
        builder.register(
            import_path,
            "query",
            Some("row"),
            Roots {
                paths: &paths,
                read: &read,
            },
            None,
        );
    }
    let index = builder.build();
    let helper = index.get("pkg.mod", "run").unwrap();
    assert_eq!(helper.positional, ["query", "row"]);
}

#[test]
fn a_build_on_a_worker_thread_finds_the_helpers_a_module_imports_under_another_name() {
    let helpers = Source::new("from typing import Annotated\nimport sqlty\ndef run(query: Annotated[str, sqlty.SQL]):\n    pass\n", (3, 14)).unwrap().named(Some("h"));
    let mut builder = Builder::new((3, 14));
    let found = helpers_of(&helpers);
    builder.add_found("h", Arc::new(Module::parsed(Arc::new(helpers))), &found);
    let user = Module::new(Arc::from("from h import run as go\n"), "u", (3, 14));
    builder.add_found("u", Arc::new(user), &Dict::new());
    let pool = rayon::ThreadPoolBuilder::new()
        .num_threads(1)
        .build()
        .unwrap();
    let index = pool.install(|| builder.build());
    assert!(index.names().contains("go"));
}

#[test]
fn an_index_over_another_reads_the_modules_and_helpers_of_both() {
    let helpers = "from typing import Annotated\nimport sqlty\ndef run(query: Annotated[str, sqlty.SQL]):\n    pass\n";
    let source = Arc::new(Source::new(helpers, (3, 14)).unwrap().named(Some("lib.db")));
    let found = helpers_of(&source);
    let shared = || {
        let mut builder = Builder::new((3, 14));
        builder.add_found(
            "lib.db",
            Arc::new(Module::parsed(Arc::clone(&source))),
            &found,
        );
        builder
    };
    let wider = shared().build();
    let under = shared().build_over(None, &wider);
    let mut own = Builder::new((3, 14));
    let app = Module::new(Arc::from("from lib.db import run\n"), "app", (3, 14));
    own.add_found("app", Arc::new(app), &Dict::new());
    let index = own.build_over(Some(under), &wider);
    assert!(index.has_helpers() && index.helpers_in("lib.db").is_some());
    assert!(index.get("lib.db", "run").is_some() && index.source("app").is_some());
    let mut fork = index.fork();
    let plain = Module::new(Arc::from("x = 1\n"), "plain", (3, 14));
    fork.add_found("plain", Arc::new(plain), &Dict::new());
    let read = |_: &Path| None;
    let roots = Roots {
        paths: &[],
        read: &read,
    };
    fork.register("lib.db.go", "query", None, roots, None);
    let forked = fork.build();
    assert!(forked.get("lib.db", "run").is_some() && forked.get("lib.db", "go").is_some());
    assert!(forked.names().contains("run") && forked.module("lib.db").is_some());
}

#[test]
fn an_overlay_adds_modules_only_it_sees() {
    let mut builder = Builder::new((3, 14));
    let a = Arc::new(Module::new(Arc::from("x = 1\n"), "a", (3, 14)));
    builder.add_found("a", a, &Dict::new());
    let shared = builder.build();
    let mut overlay = shared.overlay();
    let helpers = Arc::new(Module::new(Arc::from("y = 1\n"), "helpers", (3, 14)));
    overlay.add_found("helpers", helpers, &Dict::new());
    let overlay = overlay.build();
    assert!(overlay.module("a").is_some() && overlay.module("helpers").is_some());
    assert!(shared.module("helpers").is_none());
}

use crate::common::*;
use sqlty_python::project::*;
use sqlty_python::project::{Kind, Read};
use std::sync::atomic::{AtomicBool, Ordering};

struct Tree(Vec<&'static str>);

impl Files for Tree {
    fn read(&self, path: &Path) -> Read {
        match self.0.iter().any(|file| Path::new(file) == path) {
            true => Read::Text(Vec::new()),
            false => Read::Missing,
        }
    }

    fn list(&self, path: &Path) -> Listing {
        let mut entries = Vec::new();
        for file in &self.0 {
            if let Ok(rest) = Path::new(file).strip_prefix(path) {
                if let Some(name) = rest.components().next() {
                    let name = name.as_os_str().to_string_lossy().into_owned();
                    entries.push((name, Kind::File));
                }
            }
        }
        match entries.is_empty() {
            true => Listing::Missing,
            false => Listing::Entries(entries),
        }
    }
}

fn packages() -> Packages {
    Packages::new(Box::new(Tree(vec![
        "/w/src/pkg/__init__.py",
        "/w/src/pkg/sub/__init__.py",
        "/w/src/pkg/sub/mod.py",
        "/w/src/pkg/data.v2.py",
        "/w/scripts/run.py",
    ])))
}

#[test]
fn a_module_is_named_by_its_packages_then_by_each_root() {
    let packages = packages();
    let names = |path: &str, roots: &[&str]| {
        let roots: Vec<PathBuf> = roots.iter().map(PathBuf::from).collect();
        packages.names(Path::new(path), &packages.roots(&roots, Path::new("/w")))
    };
    assert_eq!(names("/w/src/pkg/sub/mod.py", &[]), ["pkg.sub.mod"]);
    assert_eq!(
        names("/w/src/pkg/sub/__init__.py", &["src"]),
        ["pkg.sub", "src.pkg.sub"]
    );
    assert_eq!(names("/w/src/pkg/data.v2.py", &[]), ["pkg.data.v2"]);
    assert_eq!(
        names("/w/scripts/run.py", &[".", "scripts", "missing"]),
        ["run", "scripts.run", "w.scripts.run"]
    );
    assert_eq!(names("/w/scripts/__init__.py", &["scripts"]), ["scripts"]);
    assert_eq!(names("/elsewhere/.hidden.py", &["."]), [".hidden"]);
    assert_eq!(names("/elsewhere/run", &[]), ["run"]);
    assert_eq!(names("/__init__.py", &[]), ["__init__"]);
}

#[test]
fn a_file_of_a_namespace_folder_is_named_from_the_script_folder() {
    let packages = Packages::new(Box::new(Tree(vec![
        "/w/scripts/run.py",
        "/w/scripts/lib/rows.py",
        "/w/scripts/lib/deep/__init__.py",
        "/w/scripts/regular/__init__.py",
        "/w/scripts/regular/rows.py",
        "/w/scripts/shadowed.py",
        "/w/scripts/shadowed/rows.py",
        "/w/scripts/json/rows.py",
        "/w/scripts/email/__init__.py",
        "/w/scripts/email/plain/rows.py",
        "/w/scripts/taken/rows.py",
        "/w/scripts/module/rows.py",
        "/w/scripts/not-a-name/rows.py",
        "/w/scripts/spread/rows.py",
        "/w/scripts/spread/taken/rows.py",
        "/w/scripts/spread/module/rows.py",
        "/w/scripts/spread/package/rows.py",
        "/w/scripts/spread/both.py",
        "/w/scripts/spread/both/__init__.py",
        "/w/src/spread/rows.py",
        "/w/src/spread/taken/__init__.py",
        "/w/src/spread/module.py",
        "/w/src/spread/package/rows/__init__.py",
        "/w/src/taken/__init__.py",
        "/w/src/module.py",
    ])));
    let folder = Path::new("/w/scripts");
    let roots = [PathBuf::from("/w/src")];
    for (path, expected) in [
        ("lib/rows.py", Some("lib.rows")),
        ("lib/deep/__init__.py", Some("lib.deep")),
        ("email/plain/rows.py", Some("email.plain.rows")),
        ("run.py", None),
        ("regular/rows.py", None),
        ("shadowed/rows.py", None),
        ("json/rows.py", None),
        ("taken/rows.py", None),
        ("module/rows.py", None),
        ("not-a-name/rows.py", None),
        ("spread/rows.py", Some("spread.rows")),
        ("spread/taken/rows.py", None),
        ("spread/module/rows.py", None),
        ("spread/package/rows.py", Some("spread.package.rows")),
        ("spread/both.py", None),
        ("spread/both/__init__.py", Some("spread.both")),
        ("spread/unsaved.py", Some("spread.unsaved")),
    ] {
        let name = packages
            .script(folder, &roots, (3, 14))
            .name(&folder.join(path));
        assert_eq!(name.as_deref(), expected, "{path}");
    }
    assert_eq!(
        (packages.script(folder, &roots, (3, 14))).name(Path::new("/w/src/module.py")),
        None
    );
    for (path, expected) in [
        ("/w/scripts/regular/rows.py", Some("/w/scripts")),
        ("/w/scripts/lib/rows.py", Some("/w/scripts/lib")),
        ("/", None),
    ] {
        assert_eq!(
            packages.package_root(Path::new(path)),
            expected.map(Path::new)
        );
    }
}

struct Appearing(Arc<AtomicBool>);

impl Files for Appearing {
    fn read(&self, _: &Path) -> Read {
        match self.0.load(Ordering::Relaxed) {
            true => Read::Text(Vec::new()),
            false => Read::Missing,
        }
    }

    fn list(&self, _: &Path) -> Listing {
        Listing::Missing
    }
}

#[test]
fn a_file_another_process_adds_is_seen_once_the_answers_are_forgotten() {
    let added = Arc::new(AtomicBool::new(false));
    let mut packages = Packages::new(Box::new(Appearing(Arc::clone(&added))));
    let (path, roots) = (Path::new("/s/lib/rows.py"), [PathBuf::from("/src")]);
    let hidden = |packages: &Packages| {
        packages
            .script(Path::new("/s"), &roots, (3, 14))
            .name(path)
            .is_none()
    };
    assert!(!hidden(&packages));
    added.store(true, Ordering::Relaxed);
    assert!(!hidden(&packages));
    let told = packages.forget();
    assert!(hidden(&packages));
    assert!(!packages.tell(&told));
    let told = packages.forget();
    assert!(packages.tell(&told));
}

#[test]
fn roots_are_the_checked_directories_and_package_roots() {
    let packages = packages();
    let paths = [PathBuf::from("src/pkg"), PathBuf::from("scripts/run.py")];
    let files = [
        PathBuf::from("/w/src/pkg/sub/mod.py"),
        PathBuf::from("/w/src/pkg/sub/other.py"),
        PathBuf::from("/w/src/pkg/__init__.py"),
        PathBuf::from("/w/scripts/run.py"),
    ];
    assert_eq!(
        packages.checked_roots(&paths, &files, Path::new("/w")),
        [
            PathBuf::from("/w/src/pkg"),
            PathBuf::from("/w/scripts"),
            PathBuf::from("/w/src")
        ]
    );
    assert_eq!(
        helper_roots(
            Some(Path::new("/p")),
            &[PathBuf::from("/p/app"), PathBuf::from("/q")],
            &[PathBuf::from("/p")]
        ),
        [
            PathBuf::from("/p/src"),
            PathBuf::from("/p"),
            PathBuf::from("/p/app")
        ]
    );
    assert_eq!(
        helper_roots(None, &[PathBuf::from("/q")], &[]),
        [PathBuf::from("/q")]
    );
}

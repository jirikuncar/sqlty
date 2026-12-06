//! What `Disk` reads of the file system: links, file contents and paths that do not exist.

use std::path::Path;
use std::sync::Arc;

use sqlty_project::{Disk, Shared};
use sqlty_python::project::{Files, Kind, Listing, Read};

#[cfg(unix)]
#[test]
fn links_are_listed_as_what_they_point_to() {
    use std::os::unix::fs::symlink;

    let root = std::env::temp_dir().join(format!("sqlty-disk-{}", std::process::id()));
    std::fs::create_dir_all(root.join("dir")).unwrap();
    std::fs::write(root.join("a.py"), "").unwrap();
    symlink(root.join("a.py"), root.join("to-file")).unwrap();
    symlink(root.join("dir"), root.join("to-dir")).unwrap();
    symlink(root.join("missing"), root.join("broken")).unwrap();
    let Listing::Entries(mut entries) = Disk.list(&root) else {
        panic!("lists");
    };
    entries.sort();
    let link = Disk.is_link(&root.join("to-file"));
    let plain = Disk.is_link(&root.join("a.py"));
    std::fs::remove_dir_all(&root).unwrap();
    assert_eq!(
        entries,
        [
            ("a.py".to_string(), Kind::File),
            ("broken".to_string(), Kind::Other),
            ("dir".to_string(), Kind::Dir),
            ("to-dir".to_string(), Kind::LinkedDir),
            ("to-file".to_string(), Kind::File),
        ]
    );
    assert!(link && !plain);
}

#[test]
fn reads_files_and_resolves_the_part_that_exists() {
    let root = std::env::temp_dir().join(format!("sqlty-disk-read-{}", std::process::id()));
    std::fs::create_dir_all(&root).unwrap();
    std::fs::write(root.join("a.py"), "x = 1\n").unwrap();
    let read = Disk.read(&root.join("a.py"));
    let missing = Disk.read(&root.join("missing.py"));
    let unlisted = Disk.list(&root.join("missing"));
    let resolved = Disk.canonical(&root.join("missing/b.py"));
    let canonical = std::fs::canonicalize(&root).unwrap();
    std::fs::remove_dir_all(&root).unwrap();
    assert!(matches!(read, Read::Text(text) if text == b"x = 1\n"));
    assert!(matches!(missing, Read::Missing));
    assert!(matches!(unlisted, Listing::Missing));
    assert_eq!(resolved, canonical.join("missing/b.py"));
}

#[test]
fn text_drops_a_leading_byte_order_mark() {
    let root = std::env::temp_dir().join(format!("sqlty-bom-{}", std::process::id()));
    std::fs::create_dir_all(&root).unwrap();
    std::fs::write(root.join("bom.py"), "\u{feff}x = 1\n").unwrap();
    std::fs::write(root.join("plain.py"), "x = 1\n").unwrap();
    let files = Shared(Arc::new(Disk));
    let texts = [
        files.text(&root.join("bom.py")),
        files.text(&root.join("plain.py")),
    ];
    std::fs::remove_dir_all(&root).unwrap();
    assert_eq!(
        texts,
        [Some("x = 1\n".to_string()), Some("x = 1\n".to_string())]
    );
}

#[test]
fn a_relative_path_that_does_not_exist_stays() {
    let missing = Path::new("no-such-dir/x.py");
    assert_eq!(Disk.canonical(missing), missing);
}

#[cfg(unix)]
#[test]
fn a_schema_glob_stops_at_a_link_that_loops_and_walks_deep_trees() {
    use std::os::unix::fs::symlink;

    let root = std::env::temp_dir().join(format!("sqlty-disk-glob-{}", std::process::id()));
    let deep = (0..70).fold(root.join("db"), |path, i| path.join(format!("d{i}")));
    std::fs::create_dir_all(&deep).unwrap();
    std::fs::write(deep.join("deep.sql"), "").unwrap();
    std::fs::create_dir_all(root.join("db/other")).unwrap();
    std::fs::write(root.join("db/other/a.sql"), "").unwrap();
    symlink(root.join("db"), root.join("db/other/up")).unwrap();
    symlink(root.join("db/other"), root.join("db/same")).unwrap();
    std::fs::create_dir_all(root.join("db/x")).unwrap();
    std::fs::create_dir_all(root.join("db/y")).unwrap();
    symlink(root.join("db/y"), root.join("db/x/to-y")).unwrap();
    symlink(root.join("db/x"), root.join("db/y/to-x")).unwrap();
    let found = sqlty_python::project::schema_files(&["db/**/*.sql".to_string()], &root, &Disk);
    std::fs::remove_dir_all(&root).unwrap();
    let (files, _) = found.expect("finds");
    let names: Vec<_> = files
        .iter()
        .map(|file| file.strip_prefix(&root).unwrap().components().count())
        .collect();
    assert_eq!(files.len(), 3, "{files:?}");
    assert!(files.iter().any(|file| file.ends_with("db/same/a.sql")));
    assert_eq!(names.iter().max(), Some(&72));
}

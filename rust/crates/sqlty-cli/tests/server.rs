//! The workspace `sqlty server` reads, on files on the disk.

use std::path::Path;

use sqlty_cli::server::RustWorkspace;
use sqlty_lsp::Workspace;

const MODELS: &str = "from typing import TypedDict\n\n\nclass User(TypedDict):\n    id: int | None\n    name: str | None\n";

fn selecting(columns: &str) -> String {
    format!("from models import User\nfrom sqlty import SQL\n\nq = SQL[User](\"--sql\\nSELECT {columns} FROM users\")\n")
}

fn reported(workspace: &mut RustWorkspace, path: &Path, text: &str) -> Result<Vec<String>, String> {
    let found = workspace.check(path, text)?;
    Ok((found.into_iter())
        .filter_map(|found| Some(found.message.split_once(' ')?.0.to_string()))
        .collect())
}

#[test]
fn a_closed_buffer_is_read_from_the_disk_again() {
    let root = std::env::temp_dir().join(format!("sqlty-closed-{}", std::process::id()));
    std::fs::create_dir_all(&root).expect("made");
    let root = root.canonicalize().expect("exists");
    let named = selecting("id, name");
    for (name, text) in [
        (
            "sqlty.toml",
            "schema = \"schema.sql\"\nrules = { redundant-optional = \"warn\" }\n",
        ),
        (
            "schema.sql",
            "CREATE TABLE users (id INT NOT NULL, name TEXT NOT NULL, bio TEXT);\n",
        ),
        ("models.py", MODELS),
        ("named.py", &named),
        ("maybe.py", &selecting("id, bio AS name")),
    ] {
        std::fs::write(root.join(name), text).expect("written");
    }
    let (path, maybe) = (root.join("named.py"), root.join("maybe.py"));
    let mut workspace = RustWorkspace::root(&root, (3, 14), Vec::new()).expect("opens");
    assert_eq!(
        reported(&mut workspace, &path, &named).expect("checks"),
        ["User.id"]
    );

    reported(&mut workspace, &maybe, &selecting("NULL AS id, name")).expect("checks");
    assert_eq!(
        reported(&mut workspace, &path, &named).expect("checks"),
        ["User.name"]
    );
    assert!(!workspace.closed(&maybe));
    assert_eq!(
        reported(&mut workspace, &path, &named).expect("checks"),
        ["User.id"]
    );

    let unsaved = root.join("unsaved.py");
    reported(&mut workspace, &unsaved, &selecting("NULL AS id, name")).expect("checks");
    assert_eq!(reported(&mut workspace, &path, &named), Ok(Vec::new()));
    assert!(workspace.closed(&unsaved));
    assert_eq!(
        reported(&mut workspace, &path, &named).expect("checks"),
        ["User.id"]
    );
    std::fs::remove_dir_all(&root).expect("removed");
}

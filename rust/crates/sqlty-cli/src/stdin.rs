use std::path::{Path, PathBuf};
use std::sync::Arc;

use sqlty_project::Shared;
use sqlty_python::project::{Files, Listing, Read};

use crate::args::Common;
use crate::host::Host;
use crate::open::{open_workspace, pure, Opening};

/// Whether the one path named is `-`: the source comes from standard input.
pub(crate) fn named(common: &Common) -> bool {
    matches!(&common.paths[..], [path] if path == Path::new("-"))
}

/// `rewrite -`: rewrite standard input as the file `filename` of its project and print it.
pub(crate) fn rewrite(
    host: &mut dyn Host,
    mut common: Common,
    opening: Opening,
    filename: Option<&Path>,
    keep_lines: bool,
) -> Result<i32, String> {
    let text = host.stdin()?;
    let path = pure(filename.unwrap_or(Path::new("stdin.py")));
    let overlay = Overlay {
        files: host.files(),
        path: host.cwd().join(&path),
        text: text.clone().into_bytes(),
    };
    common.paths = vec![path.clone()];
    let opening = Opening {
        files: Some(Shared(Arc::new(overlay))),
        ..opening
    };
    let mut workspace = open_workspace(host, &common, opening)?;
    let Some(source) = workspace.text(&path).map(str::to_string) else {
        host.out(&text);
        return Ok(0);
    };
    let settings = workspace.settings(&path)?;
    if !common.quiet {
        crate::report_skipped(
            host,
            &path,
            &sqlty_project::skipped_strings(&source, &settings),
        );
    }
    let rewritten = match keep_lines {
        true => sqlty_project::rewritten_keeping_lines(&source, &settings),
        false => sqlty_project::rewritten(&source, &settings),
    };
    host.out(&crate::encoded(text.as_bytes(), &rewritten));
    Ok(0)
}

struct Overlay {
    files: Arc<dyn Files + Send + Sync>,
    path: PathBuf,
    text: Vec<u8>,
}

impl Files for Overlay {
    fn read(&self, path: &Path) -> Read {
        match path == self.path {
            true => Read::Text(self.text.clone()),
            false => self.files.read(path),
        }
    }

    fn list(&self, path: &Path) -> Listing {
        self.files.list(path)
    }

    fn canonical(&self, path: &Path) -> PathBuf {
        self.files.canonical(path)
    }

    fn is_link(&self, path: &Path) -> bool {
        self.files.is_link(path)
    }
}

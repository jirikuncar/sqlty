use std::path::{Path, PathBuf};
use std::sync::Arc;

use clap::Args;
use sqlty_project::Shared;
use sqlty_python::project::{Files, Listing, Read};

use crate::args::{Change, Common};
use crate::host::Host;
use crate::open::{open_workspace, pure, Opening};

pub(crate) fn named(common: &Common) -> bool {
    matches!(&common.paths[..], [path] if path == Path::new("-"))
}

#[derive(Args)]
pub(crate) struct Stdin {
    /// With the path `-`, the file standard input stands for: its project's configuration
    /// and schema apply (default: stdin.py in the current directory)
    #[arg(long, value_name = "PATH")]
    stdin_filename: Option<PathBuf>,
    #[arg(long, hide = true)]
    keep_lines: bool,
}

impl Stdin {
    pub(crate) fn unused(&self) -> Result<(), String> {
        match (&self.stdin_filename, self.keep_lines) {
            (Some(_), _) => Err("--stdin-filename needs the path -".to_string()),
            (None, true) => Err("--keep-lines needs the path -".to_string()),
            (None, false) => Ok(()),
        }
    }

    pub(crate) fn rewrite(
        &self,
        host: &mut dyn Host,
        common: Common,
        change: &Change,
        opening: Opening,
    ) -> Result<i32, String> {
        match change.check || change.diff {
            true => Err("--check and --diff take files, not -".to_string()),
            false => rewrite(host, common, opening, self),
        }
    }
}

fn rewrite(
    host: &mut dyn Host,
    mut common: Common,
    opening: Opening,
    stdin: &Stdin,
) -> Result<i32, String> {
    let text = host.stdin()?;
    let path = pure(
        stdin
            .stdin_filename
            .as_deref()
            .unwrap_or(Path::new("stdin.py")),
    );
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
    let rewritten = match stdin.keep_lines {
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

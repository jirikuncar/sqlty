use std::path::{Path, PathBuf};
use std::sync::Arc;

use sqlty_python::project::{normalized, Files, Kind, Listing, Read};

/// The files `std::fs` reads: a directory or an unreadable file is missing.
pub struct Disk;

impl Files for Disk {
    fn read(&self, path: &Path) -> Read {
        std::fs::read(path).map_or(Read::Missing, Read::Text)
    }

    fn list(&self, path: &Path) -> Listing {
        let Ok(entries) = std::fs::read_dir(path) else {
            return Listing::Missing;
        };
        let entries = entries.flatten().map(|entry| {
            let name = entry.file_name().to_string_lossy().into_owned();
            let own = entry.file_type();
            let linked = own.as_ref().is_ok_and(std::fs::FileType::is_symlink);
            let target = match own {
                Ok(_) if linked => std::fs::metadata(entry.path()).map(|meta| meta.file_type()),
                own => own,
            };
            let kind = match target {
                Ok(kind) if kind.is_dir() && linked => Kind::LinkedDir,
                Ok(kind) if kind.is_dir() => Kind::Dir,
                Ok(kind) if kind.is_file() => Kind::File,
                _ => Kind::Other,
            };
            (name, kind)
        });
        Listing::Entries(entries.collect())
    }

    fn is_link(&self, path: &Path) -> bool {
        std::fs::symlink_metadata(path).is_ok_and(|meta| meta.file_type().is_symlink())
    }

    fn canonical(&self, path: &Path) -> PathBuf {
        let path = normalized(path);
        let mut rest = Vec::new();
        let mut prefix = path.as_path();
        loop {
            if let Ok(resolved) = std::fs::canonicalize(prefix) {
                return rest
                    .iter()
                    .rev()
                    .fold(resolved, |path, name| path.join(name));
            }
            match (prefix.parent(), prefix.file_name()) {
                (Some(parent), Some(name)) => {
                    rest.push(name.to_os_string());
                    prefix = parent;
                }
                _ => return path,
            }
        }
    }
}

/// A host's files, shared by the parts of a project.
#[derive(Clone)]
pub struct Shared(pub Arc<dyn Files + Send + Sync>);

impl Files for Shared {
    fn read(&self, path: &Path) -> Read {
        self.0.read(path)
    }

    fn list(&self, path: &Path) -> Listing {
        self.0.list(path)
    }

    fn canonical(&self, path: &Path) -> PathBuf {
        self.0.canonical(path)
    }

    fn is_link(&self, path: &Path) -> bool {
        self.0.is_link(path)
    }
}

impl Shared {
    /// The UTF-8 text of the file at `path`, a leading BOM dropped; `None` when it is
    /// missing, unread or not UTF-8.
    pub fn text(&self, path: &Path) -> Option<String> {
        match self.0.read(path) {
            Read::Text(data) => {
                let text = String::from_utf8(data).ok()?;
                Some(match text.strip_prefix('\u{feff}') {
                    Some(rest) => rest.to_string(),
                    None => text,
                })
            }
            Read::Missing | Read::Unread => None,
        }
    }
}

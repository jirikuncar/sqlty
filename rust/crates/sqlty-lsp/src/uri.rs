use std::path::{Path, PathBuf};

use lsp_types::Uri;

#[cfg(not(target_os = "unknown"))]
pub(crate) fn to_path(uri: &Uri) -> Option<PathBuf> {
    url::Url::parse(uri.as_str()).ok()?.to_file_path().ok()
}

#[cfg(not(target_os = "unknown"))]
pub(crate) fn from_path<P: AsRef<Path> + ?Sized>(path: &P) -> Option<Uri> {
    url::Url::from_file_path(path).ok()?.as_str().parse().ok()
}

#[cfg(target_os = "unknown")]
pub(crate) fn to_path(_: &Uri) -> Option<PathBuf> {
    None
}

#[cfg(target_os = "unknown")]
pub(crate) fn from_path<P: AsRef<Path> + ?Sized>(_: &P) -> Option<Uri> {
    None
}

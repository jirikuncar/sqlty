use std::path::{Path, PathBuf};
use std::str::FromStr;

use lsp_types::Uri;

pub(crate) fn to_path(uri: &Uri) -> Option<PathBuf> {
    url::Url::parse(uri.as_str()).ok()?.to_file_path().ok()
}

pub(crate) fn from_path<P: AsRef<Path> + ?Sized>(path: &P) -> Option<Uri> {
    Uri::from_str(url::Url::from_file_path(path).ok()?.as_str()).ok()
}

use std::path::Path;

use sqlty_zed::{configured, executable, found, kept, package, to_install};
use zed_extension_api::{Architecture, Os};

#[test]
fn each_platform_installs_its_npm_package() {
    let cases = [
        (
            Os::Mac,
            Architecture::Aarch64,
            "@sqlty/cli-darwin-arm64",
            "sqlty",
        ),
        (
            Os::Mac,
            Architecture::X8664,
            "@sqlty/cli-darwin-x64",
            "sqlty",
        ),
        (
            Os::Linux,
            Architecture::Aarch64,
            "@sqlty/cli-linux-arm64",
            "sqlty",
        ),
        (
            Os::Linux,
            Architecture::X8664,
            "@sqlty/cli-linux-x64",
            "sqlty",
        ),
        (
            Os::Windows,
            Architecture::Aarch64,
            "@sqlty/cli-win32-arm64",
            "sqlty.exe",
        ),
        (
            Os::Windows,
            Architecture::X8664,
            "@sqlty/cli-win32-x64",
            "sqlty.exe",
        ),
    ];
    for (os, arch, name, binary) in cases {
        let package = package(os, arch).unwrap();
        assert_eq!((package.name.as_str(), package.executable), (name, binary));
    }
}

#[test]
fn a_platform_without_a_package_asks_for_a_configured_path() {
    let error = package(Os::Linux, Architecture::X86).err().unwrap();
    assert!(error.contains("lsp.sqlty.binary.path"), "{error}");
}

#[test]
fn the_executable_is_in_the_package_bin_directory() {
    let package = package(Os::Linux, Architecture::X8664).unwrap();
    assert_eq!(
        executable(Path::new("/work/sqlty"), &package),
        Path::new("/work/sqlty/node_modules/@sqlty/cli-linux-x64/bin/sqlty"),
    );
}

#[test]
fn the_newest_version_is_installed_once() {
    assert_eq!(
        to_install(Ok("0.11.0".into()), None),
        Ok(Some("0.11.0".into()))
    );
    assert_eq!(
        to_install(Ok("0.11.0".into()), Some("0.10.0".into())),
        Ok(Some("0.11.0".into()))
    );
    assert_eq!(
        to_install(Ok("0.11.0".into()), Some("0.11.0".into())),
        Ok(None)
    );
}

#[test]
fn offline_the_installed_version_keeps_running() {
    assert_eq!(
        to_install(Err("offline".into()), Some("0.10.0".into())),
        Ok(None)
    );
    assert_eq!(
        to_install(Err("offline".into()), None),
        Err("offline".into())
    );
}

#[test]
fn a_relative_configured_path_is_read_from_the_worktree_root() {
    assert_eq!(
        configured("/project", ".venv/bin/sqlty"),
        "/project/.venv/bin/sqlty"
    );
    assert_eq!(
        configured("/project", "/usr/local/bin/sqlty"),
        "/usr/local/bin/sqlty"
    );
}

#[test]
fn a_configured_path_comes_before_the_one_on_path() {
    let on_path = || Some("/usr/bin/sqlty".to_string());
    assert_eq!(
        found("/project", Some("bin/sqlty".into()), on_path),
        Some("/project/bin/sqlty".into())
    );
    assert_eq!(
        found("/project", None, on_path),
        Some("/usr/bin/sqlty".into())
    );
    assert_eq!(found("/project", None, || None), None);
}

#[test]
fn a_failed_update_keeps_the_installed_version() {
    assert_eq!(kept(Err("no space".into()), Some("0.10.0".into())), Ok(()));
    assert_eq!(kept(Err("no space".into()), None), Err("no space".into()));
    assert_eq!(kept(Ok(()), None), Ok(()));
}

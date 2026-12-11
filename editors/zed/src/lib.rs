use std::path::{Path, PathBuf};

use zed_extension_api::{
    self as zed, Architecture, LanguageServerId, LanguageServerInstallationStatus, Os, Result,
    settings::LspSettings,
};

pub struct Package {
    pub name: String,
    pub executable: &'static str,
}

pub fn package(os: Os, arch: Architecture) -> Result<Package> {
    let platform = match os {
        Os::Mac => "darwin",
        Os::Linux => "linux",
        Os::Windows => "win32",
    };
    let cpu = match arch {
        Architecture::Aarch64 => "arm64",
        Architecture::X8664 => "x64",
        Architecture::X86 => {
            return Err("sqlty publishes no executable for 32-bit x86: install sqlty and set lsp.sqlty.binary.path".into());
        }
    };
    let executable = match os {
        Os::Windows => "sqlty.exe",
        Os::Mac | Os::Linux => "sqlty",
    };
    Ok(Package {
        name: format!("@sqlty/cli-{platform}-{cpu}"),
        executable,
    })
}

pub fn executable(work_dir: &Path, package: &Package) -> PathBuf {
    work_dir
        .join("node_modules")
        .join(&package.name)
        .join("bin")
        .join(package.executable)
}

pub fn to_install(latest: Result<String>, installed: Option<String>) -> Result<Option<String>> {
    match (latest, installed) {
        (Ok(latest), Some(installed)) if latest == installed => Ok(None),
        (Ok(latest), _) => Ok(Some(latest)),
        (Err(_), Some(_)) => Ok(None),
        (Err(error), None) => Err(error),
    }
}

pub fn configured(root: &str, path: &str) -> String {
    Path::new(root).join(path).to_string_lossy().into_owned()
}

fn install(id: &LanguageServerId) -> Result<String> {
    let (os, arch) = zed::current_platform();
    let package = package(os, arch)?;
    let installed = zed::npm_package_installed_version(&package.name)?;
    if let Some(version) = to_install(zed::npm_package_latest_version(&package.name), installed)? {
        zed::set_language_server_installation_status(
            id,
            &LanguageServerInstallationStatus::Downloading,
        );
        zed::npm_install_package(&package.name, &version)?;
        zed::set_language_server_installation_status(id, &LanguageServerInstallationStatus::None);
    }
    let work_dir = std::env::current_dir().map_err(|error| error.to_string())?;
    Ok(executable(&work_dir, &package)
        .to_string_lossy()
        .into_owned())
}

struct Sqlty;

impl zed::Extension for Sqlty {
    fn new() -> Self {
        Sqlty
    }

    fn language_server_command(
        &mut self,
        id: &LanguageServerId,
        worktree: &zed::Worktree,
    ) -> Result<zed::Command> {
        let (path, arguments, env) = LspSettings::for_worktree(id.as_ref(), worktree)
            .ok()
            .and_then(|settings| settings.binary)
            .map_or((None, None, None), |binary| {
                (binary.path, binary.arguments, binary.env)
            });
        let command = path
            .map(|path| configured(&worktree.root_path(), &path))
            .or_else(|| worktree.which("sqlty"))
            .map_or_else(|| install(id), Ok)?;
        Ok(zed::Command {
            command,
            args: arguments.unwrap_or_else(|| vec!["server".into()]),
            env: env.map(Vec::from_iter).unwrap_or_default(),
        })
    }
}

zed::register_extension!(Sqlty);
